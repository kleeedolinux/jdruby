//! Counters for files compiled during a Coverage session. Module numbers
//! and FuncMeta addresses are stable for the lifetime of the interpreter.
//! Method entries that received calls are rooted by the VM until clear.

use super::{Code, Cx, Module, Op, NOH};
use jdruby_ir::coverage::{Branch, Counter, Modes, Plan, Point, Span};
use jdruby_runtime as rt;
use rt::{ary_new, hash_new, hash_set, intern, root, root_scope, Thread, Value, COVERAGE_ON};
use std::collections::{HashMap, HashSet};
use std::sync::{atomic::Ordering::Relaxed, LazyLock, Mutex, MutexGuard};

#[derive(Clone, Copy)]
struct Definition {
    span: Span,
    point: Point,
}

#[derive(Clone, Default)]
struct File {
    path: String,
    /// -1 means no code, including trailing comments and blank lines.
    lines: Vec<i64>,
    /// A named eval can start far beyond the end of this file. Store the
    /// extra line counts by index without allocating all the intervening nils.
    nlines: usize,
    extra: HashMap<usize, i64>,
    first_hits: Vec<u32>,
    branches: Vec<(Branch, Vec<i64>)>,
}

#[derive(Clone, Default)]
struct Snapshot {
    modes: Modes,
    legacy: bool,
    oneshot: bool,
    files: Vec<File>,
    /// FuncMeta -> file and definition.
    defs: HashMap<usize, (usize, Definition)>,
}

struct Loaded {
    file: usize,
    first_branch: usize,
    points: Vec<Vec<Point>>,
    /// A method and its surrounding definition may start on the same line.
    /// Each instruction sequence fires its own one-shot event, even across
    /// result(clear: true) calls.
    seen: HashSet<(usize, u32)>,
}

#[derive(Default)]
struct Session {
    running: bool,
    eval: bool,
    libdir: String,
    paths: HashMap<String, usize>,
    modules: HashMap<u32, Loaded>,
    result: Snapshot,
}

#[derive(Default)]
struct Registry {
    active: Option<Session>,
    /// Like FuncMeta, source locations may outlive the Coverage session.
    /// There are no Ruby objects here. Only files compiled with method
    /// coverage need this information when the same path is loaded again.
    methods: HashMap<String, Vec<(usize, Definition)>>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Default::default);

fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The driver calls this once at startup, like the executable-lines hook.
pub fn install() {
    let os = rt::vm().c.object_space;
    rt::def_s(os, "__coverage_setup", 5, |th, _, a, _| {
        if !rt::is_string(a[4]) {
            return Err(th.type_error("expected library directory"));
        }
        let modes = Modes { lines: a[0].truthy(), branches: a[1].truthy(), methods: a[2].truthy() };
        let result = Snapshot {
            modes,
            legacy: a[0] == intern("legacy"),
            oneshot: a[0] == intern("oneshot_lines"),
            ..Default::default()
        };
        let mut guard = registry();
        if guard.active.is_some() {
            drop(guard);
            return Err(th.runtime_error("coverage measurement is already setup"));
        }
        guard.active = Some(Session { result, eval: a[3].truthy(), libdir: rt::str_lossy(a[4]), ..Default::default() });
        COVERAGE_ON.store(true, Relaxed);
        Ok(Value::NIL)
    });
    rt::def_s(os, "__coverage_running=", 1, |_, _, a, _| {
        if let Some(s) = registry().active.as_mut() {
            s.running = a[0].truthy();
        }
        Ok(a[0])
    });
    rt::def_s(os, "__coverage_result", 2, |th, _, a, _| {
        let _g = root_scope();
        match snapshot(a[0].truthy(), a[1].truthy()) {
            Some((result, calls)) => result.to_ruby(th, &calls),
            None => Err(th.runtime_error("coverage measurement is not enabled")),
        }
    });
}

/// Files loaded while suspended also need points and zero counters. Even
/// without eval coverage, a method created by class_eval with the current
/// file's name is reported under that file.
pub fn modes(path: &str, eval: bool) -> Option<Modes> {
    if !COVERAGE_ON.load(Relaxed) {
        return None;
    }
    let guard = registry();
    let s = guard.active.as_ref()?;
    if path.starts_with(&s.libdir) || path.starts_with("<internal:") {
        return None;
    }
    if eval && !s.eval {
        return (s.result.modes.methods && s.paths.contains_key(path))
            .then_some(Modes { methods: true, ..Default::default() });
    }
    Some(s.result.modes)
}

/// Install before the first activation decodes the file. Reloading starts
/// fresh line/branch counters. Calls to earlier definitions of methods
/// still count towards the same file. Eval adds code to an existing path.
pub fn register(m: &Module, plan: Plan, src: &[u8], first: i32, eval: bool) {
    let mut guard = registry();
    let Registry { active, methods } = &mut *guard;
    let Some(s) = active.as_mut() else { return };
    let path = &m.prog.file;
    let index = if let Some(&i) = s.paths.get(path) {
        if !eval {
            s.modules.retain(|_, l| l.file != i);
            s.result.files[i] = File { path: path.clone(), ..Default::default() };
        }
        i
    } else {
        let i = s.result.files.len();
        s.paths.insert(path.clone(), i);
        s.result.files.push(File { path: path.clone(), ..Default::default() });
        if s.result.modes.methods {
            if let Some(previous) = methods.get(path) {
                for &(meta, def) in previous {
                    s.result.defs.insert(meta, (i, def));
                }
            }
        }
        i
    };
    let file = &mut s.result.files[index];
    if !s.result.oneshot && s.result.modes.lines && (!eval || s.eval) {
        let count = src.split_inclusive(|&b| b == b'\n').count();
        let len = (count as i64 + first as i64 - 1).max(0) as usize;
        file.nlines = file.nlines.max(len);
        if file.extra.is_empty() && (len <= rt::SPARSE_NEW_MIN || first as i64 <= file.lines.len() as i64 + 1) {
            file.lines.resize(file.lines.len().max(len), -1);
        }
        for line in plan.lines() {
            let index = line as usize - 1;
            if let Some(hits) = file.lines.get_mut(index) {
                *hits = (*hits).max(0);
            } else if index < file.nlines {
                file.extra.entry(index).or_default();
            }
        }
    }
    let first_branch = file.branches.len();
    for b in plan.branches {
        let hits = vec![0; b.arms.len()];
        file.branches.push((b, hits));
    }
    if !plan.methods.is_empty() {
        let defs = methods.entry(path.clone()).or_default();
        for (f, span) in plan.methods {
            let fi = f.0 as usize;
            let meta = &m.func(fi).meta as *const _ as usize;
            let Some(&point) = plan.points[fi].iter().find(|p| matches!(p.counter, Counter::Method)) else { continue };
            let def = Definition { span, point };
            defs.push((meta, def));
            s.result.defs.insert(meta, (index, def));
        }
    }
    s.modules.insert(m.midx, Loaded { file: index, first_branch, points: plan.points, seen: HashSet::new() });
}

/// LLVM consumes the uninstrumented IR. Delay promotion only for modules
/// measured in this session. The baseline tier runs the same ops as tier 0.
pub(super) fn measuring(m: &Module) -> bool {
    COVERAGE_ON.load(Relaxed) && registry().active.as_ref().is_some_and(|s| {
        s.modules.contains_key(&m.midx) || s.result.modes.methods && s.paths.contains_key(&m.prog.file)
    })
}

/// Splice points into already decoded code. Account for the interpreter's
/// extra dead-temporary clears. A jump to the first op of a block must
/// also execute all counters inserted immediately before it.
pub(super) fn instrument(m: &Module, fi: usize, code: &mut Code, kills: &[Vec<(usize, u32)>]) {
    let mut points = {
        let guard = registry();
        let Some(s) = guard.active.as_ref() else { return };
        let positions = if let Some(module) = s.modules.get(&m.midx) {
            let Some(positions) = module.points.get(fi).filter(|p| !p.is_empty()) else { return };
            positions.as_slice()
        } else {
            // An old method can first be called after the file is reloaded.
            let meta = &m.func(fi).meta as *const _ as usize;
            let Some((_, def)) = s.result.defs.get(&meta) else { return };
            std::slice::from_ref(&def.point)
        };
        let mut points = Vec::with_capacity(positions.len());
        for point in positions {
            let b = point.block as usize;
            let extra = kills.get(b).map_or(0, |k| k.partition_point(|&(i, _)| i < point.inst as usize));
            let pc = code.starts[b] + point.inst + extra as u32;
            points.push((pc, point.counter));
        }
        points
    };
    points.sort_by_key(|p| p.0);
    let mut offset = vec![0u32; code.ops.len() + 1];
    for &(pc, _) in &points {
        offset[pc as usize + 1] += 1;
    }
    let mut before = 0;
    for at in &mut offset {
        before += *at;
        *at = before;
    }
    let remap = |pc: u32| if pc == NOH { NOH } else { pc + offset[pc as usize] };
    for start in &mut code.starts {
        *start = remap(*start);
    }
    let mut ops = Vec::with_capacity(code.ops.len() + points.len());
    let mut hand = if code.hand.is_empty() { vec![] } else { Vec::with_capacity(ops.capacity()) };
    let mut points = points.into_iter().peekable();
    for (pc, mut op) in std::mem::take(&mut code.ops).into_iter().enumerate() {
        while let Some((_, counter)) = points.next_if(|&(at, _)| at as usize == pc) {
            ops.push(Op::Coverage(counter));
            if !code.hand.is_empty() {
                hand.push(NOH);
            }
        }
        match &mut op {
            Op::Jump(t) => *t = remap(*t),
            Op::Br(_, t, e) | Op::BrUndef(_, t, e) => {
                *t = remap(*t);
                *e = remap(*e);
            }
            _ => {}
        }
        ops.push(op);
        if !code.hand.is_empty() {
            hand.push(remap(code.hand[pc]));
        }
    }
    code.ops = ops;
    code.hand = hand;
}

pub(super) fn hit(cx: &Cx, counter: Counter) {
    if !COVERAGE_ON.load(Relaxed) {
        return;
    }
    let mut guard = registry();
    let Some(s) = guard.active.as_mut().filter(|s| s.running) else { return };
    if matches!(counter, Counter::Method) {
        if s.result.modes.methods {
            record_call(cx, &s.result);
        }
        return;
    }
    let Some(module) = s.modules.get_mut(&cx.m.midx) else { return };
    let file = &mut s.result.files[module.file];
    match counter {
        Counter::Line(n) => {
            if s.result.oneshot {
                if module.seen.insert((cx.fi, n)) {
                    file.first_hits.push(n);
                }
                return;
            }
            let index = n as usize - 1;
            if let Some(count) = file.lines.get_mut(index).or_else(|| file.extra.get_mut(&index)) {
                *count = count.saturating_add(1);
            }
        }
        Counter::Arm(g, i) => {
            let count = &mut file.branches[module.first_branch + g as usize].1[i as usize];
            *count = count.saturating_add(1);
        }
        Counter::Method => unreachable!(),
    }
}

/// Only a def body gets this point, after binding arguments and evaluating
/// defaults. A failed call never reaches it.
fn record_call(cx: &Cx, result: &Snapshot) {
    let mut me = unsafe { (*cx.fr).data };
    if !rt::is_internal(me, rt::INT_ME) {
        return;
    }
    let m = rt::rme(me);
    if m.kind != rt::MeKind::Compiled || !result.defs.contains_key(&(m.meta_raw as usize)) {
        return;
    }
    // Repeated occurrences of a prepended module use a temporary entry
    // to resume super at the correct position.
    if m.ic[1] != 0 {
        let Some(&original) = rt::cdata(m.owner).mtable.get(&m.name.0) else { return };
        let entry = rt::rme(original);
        if entry.kind != rt::MeKind::Compiled || entry.meta_raw != m.meta_raw {
            return;
        }
        me = original;
    }
    // Each entry starts with index 0, including aliases and copies made
    // by module_function. The VM roots called entries until cleared.
    let m = rt::rme(me);
    let calls = &mut rt::vm().coverage_methods;
    if m.ic[0] == 0 {
        calls.push((me, 0));
        m.ic[0] = calls.len() as u64;
    }
    let count = &mut calls[m.ic[0] as usize - 1].1;
    *count = count.saturating_add(1);
}

fn snapshot(clear: bool, stop: bool) -> Option<(Snapshot, Vec<(Value, i64)>)> {
    let mut guard = registry();
    let s = guard.active.as_mut()?;
    let entries = &mut rt::vm().coverage_methods;
    let calls = if clear || stop { std::mem::take(entries) } else { entries.clone() };
    for &(me, _) in &calls {
        // Keep entries alive while the detached result is converted to
        // Ruby objects, even if an owner implements its own hash method.
        root(me);
        if clear || stop {
            rt::rme(me).ic[0] = 0;
        }
    }
    if stop {
        COVERAGE_ON.store(false, Relaxed);
        return guard.active.take().map(|s| (s.result, calls));
    }
    let result = s.result.clone();
    if clear {
        for file in &mut s.result.files {
            for count in &mut file.lines {
                *count = (*count).min(0);
            }
            for count in file.extra.values_mut() {
                *count = 0;
            }
            file.first_hits.clear();
            for (_, counts) in &mut file.branches {
                counts.fill(0);
            }
        }
    }
    Some((result, calls))
}

fn key(first: Value, second: Value, span: Span) -> Value {
    let [a, b, c, d] = span.map(|n| Value::fixnum(n as i64));
    root(ary_new(vec![first, second, a, b, c, d]))
}

fn lines(th: &mut Thread, file: &File) -> rt::R {
    let vals = file.lines.iter().map(|&n| if n < 0 { Value::NIL } else { root(rt::int_from_i64(n)) });
    let out = root(ary_new(vals.collect()));
    if file.nlines > file.lines.len() {
        if file.nlines >= rt::SPARSE_MAX {
            return Err(th.range_error("too many lines for Array"));
        }
        let sparse = (file.lines.len() + file.extra.len()) * 4 < file.nlines
            && rt::ary_make_sparse(out, file.nlines, false);
        if !sparse {
            rt::ary(out).resize(file.nlines, Value::NIL);
        }
        for (&index, &n) in &file.extra {
            let value = root(rt::int_from_i64(n));
            if sparse {
                rt::sparse_set(out, index, value);
            } else {
                rt::ary_set(out, index, value);
            }
        }
    }
    Ok(out)
}

fn branches(th: &mut Thread, file: &File) -> rt::R {
    let groups = root(hash_new());
    let mut id = 0i64;
    for (group, counts) in &file.branches {
        let _g = root_scope();
        let parent = key(intern(group.kind), Value::fixnum(id), group.span);
        id += 1;
        let arms = root(hash_new());
        for (&(label, span), &n) in group.arms.iter().zip(counts) {
            let arm = key(intern(label), Value::fixnum(id), span);
            id += 1;
            hash_set(th, arms, arm, rt::int_from_i64(n))?;
        }
        hash_set(th, groups, parent, arms)?;
    }
    Ok(groups)
}

impl Snapshot {
    /// Resolve live method table entries here, including uncalled methods.
    /// Aliases share the original name. A module function and a method
    /// copied with define_method each have an entry in the new owner.
    fn methods(&self, th: &mut Thread, calls: &[(Value, i64)]) -> rt::R<Vec<Value>> {
        let out: Vec<_> = self.files.iter().map(|_| root(hash_new())).collect();
        if self.defs.is_empty() {
            return Ok(out);
        }
        let _g = root_scope();
        let mut rows = HashMap::new();
        let mut counts: HashMap<_, _> = calls.iter().map(|&(me, count)| (me.0, count)).collect();
        for owner in rt::heap_objects(rt::is_class_or_module) {
            for &me in rt::cdata(owner).mtable.values() {
                let m = rt::rme(me);
                if m.kind != rt::MeKind::Compiled {
                    continue;
                }
                let Some(&(file, def)) = self.defs.get(&(m.meta_raw as usize)) else { continue };
                let count = counts.remove(&me.0).unwrap_or(0);
                let total = rows.entry((file, def.span, owner.0, m.orig_name.0)).or_insert(0i64);
                *total = total.saturating_add(count);
            }
        }
        // Already-called definitions can have been removed or replaced.
        for (me, count) in counts {
            let m = rt::rme(Value(me));
            let Some(&(file, def)) = self.defs.get(&(m.meta_raw as usize)) else { continue };
            let total = rows.entry((file, def.span, root(m.owner).0, m.orig_name.0)).or_insert(0i64);
            *total = total.saturating_add(count);
        }
        let mut rows: Vec<_> = rows.into_iter().collect();
        rows.sort_by_key(|r| r.0);
        for ((file, span, owner, name), count) in rows {
            let k = key(Value(owner), Value(name), span);
            hash_set(th, out[file], k, rt::int_from_i64(count))?;
        }
        Ok(out)
    }

    /// Build Ruby objects after releasing the session lock. Construct fresh
    /// hashes and arrays even for peek_result, so snapshots are independent.
    fn to_ruby(&self, th: &mut Thread, calls: &[(Value, i64)]) -> rt::R {
        let _g = root_scope();
        let result = root(hash_new());
        let methods = if self.modes.methods { self.methods(th, calls)? } else { vec![] };
        for (i, file) in self.files.iter().enumerate() {
            let _g = root_scope();
            let path = root(rt::str_from(&file.path));
            let lines = if self.oneshot {
                root(ary_new(file.first_hits.iter().map(|&l| Value::fixnum(l as i64)).collect()))
            } else if self.modes.lines {
                lines(th, file)?
            } else {
                Value::NIL
            };
            if self.legacy {
                hash_set(th, result, path, lines)?;
                continue;
            }
            let values = root(hash_new());
            if self.modes.lines {
                hash_set(th, values, intern(if self.oneshot { "oneshot_lines" } else { "lines" }), lines)?;
            }
            if self.modes.branches {
                let b = branches(th, file)?;
                hash_set(th, values, intern("branches"), b)?;
            }
            if self.modes.methods {
                hash_set(th, values, intern("methods"), methods[i])?;
            }
            hash_set(th, result, path, values)?;
        }
        Ok(result)
    }
}
