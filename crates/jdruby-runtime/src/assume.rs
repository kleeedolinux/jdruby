//! Method-entry assumptions of compiled code (ADR-0003).
//!
//! Every compiled unit built with deoptimisation owns an "invalid" word (an
//! `i32` global in its module). Its module init registers, per method name
//! its call sites cache, the word as a dependent of that name
//! (`jd_rt_assume_dep`). A definition change of a name (define, redefine,
//! alias, undef, remove, visibility, `define_method`, singleton methods,
//! methods added to refinements) sets the words of exactly the units that
//! depend on that name; hierarchy changes (include/prepend/extend) and
//! `using` set every registered word. Compiled code checks its word where
//! it checks its other assumptions (entry, after calls that may run Ruby
//! code, poll, handler entry) and deoptimises to the interpreter when it is
//! set; its call caches may therefore skip the global method-serial
//! comparison: an entry they hold stays valid until the word is set.
//!
//! Also here: the state behind the core-operator redefinition bits, so
//! that restoring an operator to its builtin clears its bit again
//! (`op_state`).

use crate::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

struct Deps {
    /// name symbol -> invalid words of the units depending on it
    by_name: HashMap<u64, Vec<usize>>,
    /// every registered word (once)
    all: Vec<usize>,
}

static ANY: AtomicBool = AtomicBool::new(false);
static DEPS: Mutex<Option<Deps>> = Mutex::new(None);

fn set_word(w: usize) {
    // SAFETY: registered words are globals of leaked (never freed) JIT
    // modules.
    unsafe { (*(w as *const AtomicU32)).store(1, Relaxed) }
}

/// Registers the unit invalid word `word` as depending on method `name`.
/// Called from the module init of compiled code (Ruby thread).
#[no_mangle]
pub extern "C" fn jd_rt_assume_dep(word: *mut u32, name: u64) {
    // `name` < 2^16: a core-operator redefinition bit (`REDEF_*`; symbols
    // are tagged values, never that small): invalid at once if already set
    if name < 1 << 16 && crate::vm().redef & name as u32 != 0 {
        set_word(word as usize);
        return;
    }
    let mut g = DEPS.lock().unwrap();
    let d = g.get_or_insert_with(|| Deps { by_name: HashMap::new(), all: vec![] });
    let w = word as usize;
    let v = d.by_name.entry(name).or_default();
    if !v.contains(&w) {
        v.push(w);
    }
    if !d.all.contains(&w) {
        d.all.push(w);
    }
    ANY.store(true, Relaxed);
}

/// Frozen literal of a `frozen_string_literal` site (`flags` as
/// `jd_rt_str_new`, bit 2 set): the interned fstring, pinned so that a
/// literal site may cache its address for good (interpreter op cell, LLVM
/// per-site global; the fstring table keeps it alive, so the site slots
/// are not GC roots). Called once per site on first evaluation.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_fstr_site(th: *mut crate::ThreadHead, ptr: *const u8, len: usize, flags: u64) -> Value {
    let v = crate::jd_rt_str_new(th, ptr, len, flags | 2);
    jdruby_gc::pin_permanent(v);
    v
}

/// Bit of `Inst::Regexp` opts set by lowering for a regexp literal whose
/// source is a constant (no interpolation): its Regexp is built once and
/// reused (cg23). Every tier masks it off before `jd_rt_regexp_new`.
pub const RE_STATIC: u64 = 1 << 30;

/// (module file reference, encoding, options | site << 32) -> [(source bytes, Regexp)]
type ReLits = HashMap<(usize, u64, u64), Vec<(Box<[u8]>, Value)>>;
static RE_LITS: Mutex<Option<ReLits>> = Mutex::new(None);

/// GC roots: the cached literal Regexps live for the whole process.
unsafe fn re_lit_roots(v: &mut jdruby_gc::Visitor) {
    if let Some(m) = RE_LITS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        for l in m.values() {
            for &(_, x) in l {
                v.visit_value(x);
            }
        }
    }
}

/// Cache the resolved literal directly at its instruction. Disabling this
/// fast path still requires Ruby's one object per literal identity.
pub fn re_cache() -> bool {
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("JDRUBY_RE_CACHE").as_deref() != Ok("0"))
}

// One permanent StrRef per module, shared by promoted code through the
// interpreter's original FuncMeta. Repeated eval/load of identical text
// with the same filename creates distinct modules and literals.
unsafe fn regexp_module(th: *mut crate::ThreadHead) -> usize {
    th.as_ref().and_then(|t| t.frame.as_ref())
        .and_then(|frame| frame.meta.as_ref()).map_or(0, |meta| meta.file as usize)
}

/// CRuby vm_once_dispatch: claim the site *before* any part of the
/// interpolation can run Ruby. Fibers on the same thread may re-enter,
/// but only the outer call can publish the result. A waiter owns nothing
/// until it observes an empty site, so interrupting it needs no cleanup.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_regexp_once_enter(th: *mut crate::ThreadHead, site: u64) -> Value {
    let key = (regexp_module(th), site);
    loop {
        if let Some(&re) = crate::vm().regexp_once.get(&key) {
            return re;
        }
        let current = crate::sched_current();
        match crate::vm().regexp_owners.get(&key).copied() {
            None => {
                crate::vm().regexp_owners.insert(key, current);
                return Value::NIL;
            }
            Some(owner) if owner == current => return Value::FALSE,
            Some(_) => {
                // Do not borrow the table across a switch. Another waiter
                // can also take over after a failure before we are resumed.
                let mut ready = || !crate::vm().regexp_owners.contains_key(&key);
                if crate::sched_wait(crate::Thread::from_head(th), &mut ready, None).is_err() {
                    return Value::UNDEF;
                }
            }
        }
    }
}

/// No Ruby calls, allocations in the Ruby heap or changes to the pending
/// exit. This also runs from exception handlers and inline ensure paths.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_regexp_once_finish(th: *mut crate::ThreadHead, site: u64, state: Value, value: Value) {
    if state.is_nil() {
        let key = (regexp_module(th), site);
        crate::vm().regexp_owners.remove(&key);
        if value.truthy() {
            crate::vm().regexp_once.insert(key, value);
        }
    }
}

/// A regexp literal (`opts` with `RE_STATIC`): the frozen Regexp built on
/// its first evaluation, pinned for the life of the process. `opts` bits
/// 32..63 are the literal's site (byte offset in its file, `Inst::Regexp`
/// `site`). The key includes the module, site, source, encoding and options, so one site
/// gives the same object in every tier and two sites give distinct objects
/// (`/a/.equal?(/a/)` is false, as in CRuby). Callers may keep the result in
/// a per-site slot (interpreter `Op::ReLit`, compiled code `@..fs` slots), so
/// this lookup runs once per site and tier. Without `RE_STATIC`, build a
/// fresh literal. The surrounding /o instructions own any caching.
#[no_mangle]
pub unsafe extern "C" fn jd_rt_regexp_lit(th: *mut crate::ThreadHead, src: Value, opts: u64) -> Value {
    let site = opts >> 32;
    let opts = opts & 0xffff_ffff;
    let o = opts & !RE_STATIC;
    if opts & RE_STATIC == 0 || !crate::obj::is_string(src) {
        let v = crate::entry::jd_rt_regexp_new(th, src, o);
        // every regexp literal is frozen (CRuby 3+), interpolated ones too
        if v != Value::UNDEF && !v.is_nil() {
            crate::obj::freeze(v);
        }
        return v;
    }
    let b: &[u8] = crate::obj::str_bytes(src);
    let module = regexp_module(th);
    let key = (module, crate::obj::str_enc(src), o | (site << 32));
    if let Some(l) = RE_LITS.lock().unwrap().as_ref().and_then(|m| m.get(&key)) {
        if let Some((_, v)) = l.iter().find(|(k, _)| &k[..] == b) {
            return *v;
        }
    }
    let bytes: Box<[u8]> = b.into();
    let v = crate::entry::jd_rt_regexp_new(th, src, o);
    if v != Value::UNDEF && !v.is_nil() {
        crate::obj::freeze(v);
        jdruby_gc::pin_permanent(v);
        static ROOT: std::sync::Once = std::sync::Once::new();
        ROOT.call_once(|| jdruby_gc::add_root_provider(re_lit_roots));
        let mut table = RE_LITS.lock().unwrap();
        let literals = table.get_or_insert_with(HashMap::new).entry(key).or_default();
        if let Some((_, existing)) = literals.iter().find(|(key, _)| key == &bytes) {
            return *existing;
        }
        literals.push((bytes, v));
    }
    v
}

/// Names of the core iterators whose builtins never take their block's
/// binding: the same list as jdruby-opt `envdemote::NO_SPILL` (the runtime
/// does not depend on the optimiser; crates/jdruby tests/cli.rs
/// `core_iter_lists_agree` checks they match).
pub const CORE_ITER_NAMES: &[&str] = &[
    "times", "each", "each_with_index", "each_with_object", "each_index", "each_char", "each_byte", "each_line",
    "each_key", "each_value", "each_pair", "each_slice", "each_cons", "map", "map!", "collect", "flat_map",
    "select", "select!", "filter", "filter_map", "reject", "reject!", "upto", "downto", "step", "loop", "inject",
    "reduce", "sum", "count", "any?", "all?", "none?", "find", "detect", "find_index", "index", "sort_by", "min_by",
    "max_by", "group_by", "partition", "tap", "then", "delete_if", "keep_if", "fill", "sort", "sort!", "zip",
    "uniq", "tally_by", "take_while", "drop_while", "sum", "gsub", "sub", "scan",
];
static CORE_ITERS: std::sync::OnceLock<std::collections::HashSet<&'static str>> = std::sync::OnceLock::new();
static CORE_ITER_REDEF: AtomicBool = AtomicBool::new(false);

/// Has some core iterator name got a non-builtin definition since boot?
/// Then a literal block passed to such a name may have its binding taken:
/// env demotion spills (`REDEF_CORE_ITER` is set too).
pub fn core_iter_redefined() -> bool {
    CORE_ITER_REDEF.load(Relaxed)
}

/// Unique-definition state per method name (cg14): every method entry ever
/// installed under the name is counted (all classes, modules, singletons,
/// refinements, builtins). `state` 1 = exactly one entry `me` so far;
/// 2 = more than one or removed / changed in place (sticky). The word
/// `[broken, me]` handed to compiled code (`jd_rt_name_word`) gets
/// `broken = 1` the moment the state leaves 1 and is never cleared, so a
/// call site may skip the class + serial check: while `broken == 0` every
/// receiver that resolves the name resolves it to `me`.
struct Uniq {
    by_name: HashMap<u64, (u8, u64, usize)>,
}
static UNIQ: Mutex<Option<Uniq>> = Mutex::new(None);

fn uniq_break(e: &mut (u8, u64, usize)) {
    e.0 = 2;
    if e.2 != 0 {
        // SAFETY: words are leaked, never freed
        unsafe { (*(e.2 as *const std::sync::atomic::AtomicU64)).store(1, Relaxed) }
    }
}

fn uniq_added(name: Value, me: Value) {
    let mut g = UNIQ.lock().unwrap();
    let u = g.get_or_insert_with(|| Uniq { by_name: HashMap::new() });
    let e = u.by_name.entry(name.0).or_insert((0, 0, 0));
    match e.0 {
        0 => {
            e.0 = 1;
            e.1 = me.0;
            // a word registered before the first definition (module init
            // runs before the `def`) becomes valid now
            if e.2 != 0 {
                // SAFETY: words are leaked, never freed
                unsafe { (*(e.2 as *const std::sync::atomic::AtomicU64)).store(0, Relaxed) }
            }
        }
        1 if e.1 == me.0 => {}
        1 => uniq_break(e),
        _ => {}
    }
}

/// `[broken: u64, me: u64]` word of method name `name` (module init of
/// compiled code; Ruby thread). `broken` is 1 unless the name has exactly
/// one definition now.
#[no_mangle]
pub extern "C" fn jd_rt_name_word(name: u64) -> *const u64 {
    let mut g = UNIQ.lock().unwrap();
    let u = g.get_or_insert_with(|| Uniq { by_name: HashMap::new() });
    let e = u.by_name.entry(name).or_insert((0, 0, 0));
    if e.2 == 0 {
        let w: &'static [std::sync::atomic::AtomicU64; 2] =
            Box::leak(Box::new([std::sync::atomic::AtomicU64::new(1), std::sync::atomic::AtomicU64::new(0)]));
        if e.0 == 1 {
            w[1].store(e.1, Relaxed);
            w[0].store(0, Relaxed);
        }
        e.2 = w.as_ptr() as usize;
    }
    e.2 as *const u64
}

/// Method entry `me` was installed under `name` (class.rs `add_method`):
/// the resolution of `name` may have changed, and the definition count.
pub fn method_added(name: Value, me: Value) {
    resolution_changed(name);
    if !matches!(crate::rme(me).kind, crate::MeKind::Undef) {
        uniq_added(name, me);
    } else {
        let mut g = UNIQ.lock().unwrap();
        let u = g.get_or_insert_with(|| Uniq { by_name: HashMap::new() });
        uniq_break(u.by_name.entry(name.0).or_insert((0, 0, 0)));
    }
    let vm = crate::vm();
    if !vm.booted || CORE_ITER_REDEF.load(Relaxed) {
        return;
    }
    let set = CORE_ITERS.get_or_init(|| CORE_ITER_NAMES.iter().copied().collect());
    if matches!(crate::rme(me).kind, crate::MeKind::Builtin | crate::MeKind::Undef) {
        return;
    }
    if set.contains(crate::sym_str(name)) {
        CORE_ITER_REDEF.store(true, Relaxed);
        vm.redef |= crate::REDEF_CORE_ITER;
        op_redefined(crate::REDEF_CORE_ITER);
    }
}

/// The resolution of method `name` may have changed on some class.
/// Not through `add_method` (remove_method, visibility changed in place,
/// ...): `name` is no longer known to have one definition.
pub fn method_changed(name: Value) {
    if let Some(e) = UNIQ.lock().unwrap().as_mut().and_then(|u| u.by_name.get_mut(&name.0)) {
        uniq_break(e);
    }
    resolution_changed(name)
}

pub fn resolution_changed(name: Value) {
    if !ANY.load(Relaxed) {
        return;
    }
    let mut g = DEPS.lock().unwrap();
    if let Some(d) = g.as_mut() {
        if let Some(v) = d.by_name.remove(&name.0) {
            v.into_iter().for_each(set_word);
        }
    }
}

/// Method resolution may have changed for many names (ancestor chains,
/// active refinements): every unit is invalidated.
pub fn all_changed() {
    if !ANY.load(Relaxed) {
        return;
    }
    let mut g = DEPS.lock().unwrap();
    if let Some(d) = g.as_mut() {
        std::mem::take(&mut d.all).into_iter().for_each(set_word);
        d.by_name.clear();
    }
    ANY.store(false, Relaxed);
}

/// Redefinition bit of operator `name` on class `c` (0: not a core
/// operator with an inline fast path).
pub fn op_bit(c: Value, name: Value) -> u32 {
    use crate::*;
    let cc = &vm().c;
    if c == cc.integer {
        match sym_str(name) {
            "+" | "-" | "*" | "/" | "%" => REDEF_INT_ARITH,
            "<" | "<=" | ">" | ">=" | "==" | "!=" => REDEF_INT_CMP,
            _ => 0,
        }
    } else if c == cc.float {
        match sym_str(name) {
            "+" | "-" | "*" | "/" | "%" => REDEF_FLOAT_ARITH,
            "<" | "<=" | ">" | ">=" | "==" | "!=" => REDEF_FLOAT_CMP,
            _ => 0,
        }
    } else if c == cc.array {
        match sym_str(name) {
            "[]" | "[]=" | "<<" => REDEF_ARRAY_INDEX,
            _ => 0,
        }
    } else if c == cc.hash {
        match sym_str(name) {
            "[]" | "[]=" => REDEF_HASH_INDEX,
            _ => 0,
        }
    } else if c == cc.string && name == sym::EQ {
        // entry.rs jd_rt_op_eq String fast path (cg27)
        REDEF_STRING
    } else if c == cc.symbol && name == sym::EQ {
        // entry.rs jd_rt_op_eq Symbol fast path (cpx4)
        REDEF_SYMBOL_EQ
    } else if c == cc.basic_object && name == sym::NOT {
        REDEF_NOT
    } else {
        0
    }
}

/// `m` was prepended to `c`: every core operator of `c` that `m` (or a
/// module it includes) defines is no longer the builtin.
pub fn prepended(c: Value, m: Value) {
    use crate::*;
    let mut bits = 0;
    for &a in ancestors(m) {
        for &k in cdata(a).mtable.keys() {
            let b = op_bit(c, Value(k));
            if b != 0 {
                op_state(b, Value(k), None, true);
                bits |= b;
            }
        }
    }
    let vm = vm();
    if vm.booted {
        vm.redef |= bits;
        op_redefined(bits);
    }
}

/// A module can acquire an operator *after* it was prepended. Invalidate
/// the same fast paths as a prepend of an already populated module.
pub fn module_operator_changed(module: Value, name: Value) {
    use crate::*;
    let c = &vm().c;
    let mut bits = 0;
    for cls in [c.integer, c.float, c.array, c.hash, c.string, c.symbol, c.basic_object] {
        let bit = op_bit(cls, name);
        if bit != 0 && ancestors(cls).iter().take_while(|&&a| a != cls).any(|&a| a == module) {
            op_state(bit, name, None, true);
            bits |= bit;
        }
    }
    if bits != 0 {
        vm().redef |= bits;
        op_redefined(bits);
    }
}

/// Redefinition bits `bits` were set: units assuming those operators are
/// invalid.
pub fn op_redefined(bits: u32) {
    for k in 0..16 {
        if bits & (1 << k) != 0 {
            method_changed(Value(1 << k));
        }
    }
}

/// Core-operator redefinition state: for redefinition bit `bit` and
/// operator `name`, `me_fn` is the builtin function of the entry now
/// installed (None = not a builtin). Before boot it records the builtins;
/// after boot it returns whether `bit` must be set (some operator of its
/// group is not its builtin).
pub fn op_state(bit: u32, name: Value, me_fn: Option<usize>, booted: bool) -> bool {
    struct Ops {
        builtin: HashMap<(u32, u64), usize>,
        over: HashMap<u32, Vec<u64>>,
    }
    static OPS: Mutex<Option<Ops>> = Mutex::new(None);
    let mut g = OPS.lock().unwrap();
    let o = g.get_or_insert_with(|| Ops { builtin: HashMap::new(), over: HashMap::new() });
    if !booted {
        if let Some(f) = me_fn {
            o.builtin.insert((bit, name.0), f);
        }
        return false;
    }
    let is_builtin = me_fn.is_some() && o.builtin.get(&(bit, name.0)).copied() == me_fn;
    let v = o.over.entry(bit).or_default();
    v.retain(|&n| n != name.0);
    if !is_builtin {
        v.push(name.0);
    }
    !v.is_empty()
}
