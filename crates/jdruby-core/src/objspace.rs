//! Native operations for require "objspace". Do not call Ruby while inspecting
//! a raw object layout or while JDGC is reporting an allocation.
use crate::util::*;
use jdruby_runtime::*;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Once};

pub fn init() {
    vm().builtin_features.insert("objspace.so".into(), |_| {
        let os = vm().c.object_space;
        def_mf(os, "reachable_objects_from", 1, |_, _, a, _| {
            if !a[0].is_heap() {
                return Ok(Value::NIL);
            }
            let mut seen = HashSet::new();
            let mut refs = Vec::new();
            visit_references(a[0], |v| {
                if seen.insert(v) {
                    refs.push(v);
                }
            });
            let _g = root_scope();
            root_all(&refs);
            Ok(ary_new(refs))
        });
        def_mf(os, "reachable_objects_from_root", 0, |th, _, _, _| {
            let _g = root_scope();
            let groups = root_groups();
            for (_, values) in &groups {
                root_all(values);
            }
            let result = root(hash_new());
            for (name, values) in groups {
                hash_set(th, result, str_from(name), ary_new(values))?;
            }
            Ok(result)
        });
        def_mf(os, "internal_class_of", 1, |_, _, a, _| Ok(class_of(a[0])));
        def_mf(os, "internal_super_of", 1, |th, _, a, _| {
            if !is_class_or_module(a[0]) {
                return Err(th.arg_error("class or module is expected"));
            }
            let sup = cdata(a[0]).superclass;
            Ok(if sup.is_heap() { sup } else { Value::NIL })
        });
        init_tracing(os);
        init_sizes(os);
        def_mf(os, "_dump", 2, dump);
        def_mf(os, "_dump_all", 4, dump_all);
        Ok(())
    });
}

fn ruby_type(v: Value) -> &'static str {
    match kind_of_heap(v) {
        k if k == Kind::Object as u8 || k == Kind::Exception as u8 => "OBJECT",
        k if k == Kind::Class as u8 => "CLASS",
        k if k == Kind::Module as u8 => "MODULE",
        k if k == Kind::String as u8 => "STRING",
        k if k == Kind::Symbol as u8 => "SYMBOL",
        k if k == Kind::Array as u8 => "ARRAY",
        k if k == Kind::Hash as u8 => "HASH",
        k if k == Kind::Float as u8 => "FLOAT",
        k if k == Kind::Bignum as u8 => "BIGNUM",
        k if k == Kind::Range as u8 => "STRUCT",
        k if k == Kind::Struct as u8 && typed::<crate::struct_::StructData>(v).is_some() => "STRUCT",
        k if k == Kind::Regexp as u8 => "REGEXP",
        k if k == Kind::MatchData as u8 => "MATCH",
        k if k == Kind::Rational as u8 => "RATIONAL",
        k if k == Kind::Complex as u8 => "COMPLEX",
        k if k == Kind::Io as u8 && typed::<crate::io::Io>(v).is_some() => "FILE",
        _ => "DATA",
    }
}

// Approximate the CRuby 4.0 64-bit allocation sizes without sending messages
// to the object being measured. The two numbers are slot and total bytes.
fn layout(th: &mut Thread, v: Value) -> R<(usize, usize)> {
    const SLOT: usize = 40;
    fn embedded(bytes: usize, max: usize, external: usize) -> (usize, usize) {
        match [40, 80, 160, 320, 640].into_iter().find(|&s| bytes <= s && s <= max) {
            Some(slot) => (slot, slot),
            None => (SLOT, SLOT + external),
        }
    }
    if !v.is_heap() {
        return Ok((0, 0));
    }
    Ok(match kind_of_heap(v) {
        k if k == Kind::String as u8 => {
            let bytes = rstr(v).s.len() + 1;
            embedded(24 + bytes, 640, bytes)
        }
        k if k == Kind::Array as u8 => {
            let bytes = 8 * ary_len(v);
            embedded(16 + bytes, 160, bytes)
        }
        k if k == Kind::Hash as u8 => {
            let n = hash_len(v);
            if n <= 8 {
                (160, 160)
            } else {
                let cap = n.next_power_of_two();
                let bins = cap
                    * 2
                    * if cap <= 128 {
                        1
                    } else if cap <= 32768 {
                        2
                    } else {
                        4
                    };
                (SLOT, SLOT + 24 * cap + bins + 88)
            }
        }
        k if k == Kind::Struct as u8 => {
            if let Some((_, bytes)) = crate::weakmap::map_info(v) {
                return Ok((SLOT, SLOT + bytes));
            }
            let bytes = typed::<crate::struct_::StructData>(v).map_or(0, |s| 8 * s.vals().len());
            embedded(16 + bytes, 640, bytes)
        }
        k if k == Kind::Proc as u8 || k == Kind::Method as u8 || k == Kind::Time as u8 => (80, 80),
        k if k == Kind::Regexp as u8 => {
            let n = typed::<crate::regexp::Re>(v).map_or(0, |re| re.src.len());
            (SLOT, SLOT + 12 * n + 438)
        }
        k if k == Kind::Module as u8 || k == Kind::Class as u8 => (SLOT, 1048),
        k if k == Kind::Data as u8 => {
            let size = call_opt(th, vm().c.object_space, intern("__jd_dsize"), &[v])?.and_then(int_to_i64).unwrap_or(0);
            (SLOT, SLOT + size.max(0) as usize)
        }
        _ => {
            let n = ivar_list(v).len();
            embedded(16 + 8 * n, 640, 8 * n)
        }
    })
}

pub(super) fn count_result(th: &mut Thread, a: &[Value]) -> R {
    check_args(th, a, 0, 1)?;
    let Some(&h) = a.first() else { return Ok(hash_new()) };
    if !is_hash(h) {
        return Err(th.type_error("non-hash given"));
    }
    let _g = root_scope();
    let pairs = hash_pairs(h);
    root_pairs(&pairs);
    for (k, _) in pairs {
        hash_set(th, h, k, fix(0))?;
    }
    Ok(h)
}

fn init_sizes(os: Value) {
    def_mf(os, "memsize_of", 1, |th, _, a, _| Ok(usz(layout(th, a[0])?.1)));
    def_mf(os, "memsize_of_all", -1, |th, _, a, _| {
        check_args(th, a, 0, 1)?;
        let klass = a.first().copied().filter(|v| v.truthy());
        if klass.is_some_and(|c| !is_class_or_module(c)) {
            return Err(th.type_error("class or module required"));
        }
        let _g = root_scope();
        let mut total = 0;
        for v in heap_objects(visible) {
            if klass.is_none_or(|c| is_a(v, c)) {
                total += layout(th, v)?.1;
            }
        }
        Ok(usz(total))
    });
    def_mf(os, "count_objects_size", -1, |th, _, a, _| {
        let _g = root_scope();
        let h = root(count_result(th, a)?);
        let mut sizes = HashMap::new();
        let mut total = 0;
        for v in heap_objects(visible) {
            let size = layout(th, v)?.1;
            *sizes.entry(ruby_type(v)).or_insert(0) += size;
            total += size;
        }
        for (name, size) in sizes {
            hash_set(th, h, intern(&format!("T_{name}")), usz(size))?;
        }
        hash_set(th, h, intern("TOTAL"), usz(total))?;
        Ok(h)
    });
    def_mf(os, "count_tdata_objects", -1, |th, _, a, _| {
        let _g = root_scope();
        let h = root(count_result(th, a)?);
        let mut counts = HashMap::new();
        for v in heap_objects(visible) {
            if ruby_type(v) == "DATA" {
                *counts.entry(class_of(v)).or_insert(0) += 1;
            }
        }
        for (class, n) in counts {
            hash_set(th, h, class, usz(n))?;
        }
        Ok(h)
    });
    def_mf(os, "count_symbols", -1, |th, _, a, _| {
        let h = count_result(th, a)?;
        // Every symbol is currently interned in the runtime's static table.
        let keys = ["mortal_dynamic_symbol", "immortal_dynamic_symbol", "immortal_static_symbol", "immortal_symbol"].map(intern);
        let n = usz(sym_count());
        for (k, value) in keys.into_iter().zip([fix(0), fix(0), n, n]) {
            hash_set(th, h, k, value)?;
        }
        Ok(h)
    });
    def_mf(os, "count_nodes", -1, |th, _, a, _| count_result(th, a));
    def_mf(os, "count_imemo_objects", -1, |th, _, a, _| {
        let h = count_result(th, a)?;
        let mut counts = [0usize; 4];
        jdruby_gc::heap_objects(&mut |p| {
            let v = Value::from_ptr(p);
            if is_kind(v, Kind::Env) {
                counts[0] += 1;
            } else if is_kind(v, Kind::Internal) {
                match kbits(v) {
                    INT_ME => counts[1] += 1,
                    INT_CREF => counts[2] += 1,
                    INT_THROW => counts[3] += 1,
                    _ => {}
                }
            }
            false
        });
        for (k, n) in ["imemo_env", "imemo_ment", "imemo_cref", "imemo_throw_data"].into_iter().zip(counts) {
            if n > 0 {
                hash_set(th, h, intern(k), usz(n))?;
            }
        }
        Ok(h)
    });
}

fn visible(v: Value) -> bool {
    if !v.is_heap() || hdr(v).flags & FL_STACK != 0 || !hdr(v).class.is_heap() {
        return false;
    }
    let k = kind_of_heap(v);
    k != Kind::Internal as u8 && k != Kind::Env as u8 && k != Kind::IClass as u8
}

fn root_groups() -> [(&'static str, Vec<Value>); 3] {
    let vm = vm();
    let mut objects = vm.c.all();
    objects.push(vm.main_obj);
    objects.extend_from_slice(&vm.roots);
    let mut groups = [("vm", objects), ("global_tbl", vm.globals.values().map(|g| g.val).collect()), ("end_proc", vm.at_exit.clone())];
    for (_, values) in &mut groups {
        let mut seen = HashSet::new();
        values.retain(|&v| visible(v) && seen.insert(v));
    }
    groups
}

/// Direct Ruby references, including private storage such as Queue's backing
/// array. No dispatch to methods on an arbitrary object from the heap.
pub(crate) fn visit_references(obj: Value, mut visit: impl FnMut(Value)) {
    let mut add = |v| {
        if visible(v) {
            visit(v);
        }
    };
    add(class_of(obj));
    let mut i = 0;
    while let Some(slot) = ivar_slot(obj, i) {
        add(*slot);
        i += 1;
    }
    if is_array(obj) {
        if ary_is_sparse(obj) {
            for (_, v) in sparse_entries(obj) {
                add(v);
            }
        } else {
            for &v in ary_ref(obj).iter() {
                add(v);
            }
        }
    } else if is_hash(obj) {
        let h = &rhash(obj).h;
        for e in h.entries() {
            if !e.key.is_undef() {
                add(e.key);
                add(e.val);
            }
        }
        add(h.default);
        add(h.default_proc);
    } else if is_range(obj) {
        add(rrange(obj).beg);
        add(rrange(obj).end);
    } else if is_class_or_module(obj) {
        let d = cdata(obj);
        add(d.superclass);
        add(d.attached);
        for &v in d.includes.iter().chain(&d.prepends).chain(d.consts.values()).chain(d.cvars.values()) {
            add(v);
        }
    } else if is_proc(obj) {
        let p = rproc(obj);
        for v in [p.self_, p.outer_blk, p.home_lambda, p.extra] {
            add(v);
        }
    } else if is_kind(obj, Kind::Struct) {
        if let Some(s) = typed::<crate::struct_::StructData>(obj) {
            for &v in s.vals() {
                add(v);
            }
        } else {
            crate::weakmap::visit_strong_values(obj, &mut add);
        }
    } else if is_kind(obj, Kind::Method) {
        if let Some(m) = typed::<crate::proc_::MethodObj>(obj) {
            add(m.recv);
            add(m.owner);
        }
    } else if is_kind(obj, Kind::MatchData) {
        if let Some(m) = typed::<crate::regexp::Md>(obj) {
            add(m.re);
            add(m.str);
        }
    } else if is_kind(obj, Kind::Enumerator) {
        if let Some(e) = typed::<crate::enumerator::Enum>(obj) {
            add(e.recv);
            add(e.size);
            add(e.buffer);
            for &v in e.args_ref() {
                add(v);
            }
        } else if let Some(e) = typed::<crate::enumerator::Lazy>(obj) {
            add(e.src);
            for &(_, v) in &e.ops {
                add(v);
            }
        } else if let Some(e) = typed::<crate::enumerator::ArithSeq>(obj) {
            add(e.beg);
            add(e.end);
            add(e.step);
        }
    } else if is_kind(obj, Kind::Complex) {
        if let Some(c) = typed::<crate::complex::Cpx>(obj) {
            add(c.re);
            add(c.im);
        }
    } else if is_kind(obj, Kind::Time) {
        if let Some(t) = typed::<crate::time::TimeData>(obj) {
            if let crate::time::Mode::Fractional(offset) = t.mode {
                add(offset);
            }
        }
    }
}

// Allocation metadata owns its strings and stores only immediate method IDs.
// The allocated object itself is a weak key, including after tracing stops.
#[derive(Clone)]
struct Allocation {
    file: Arc<str>,
    line: u32,
    class: Option<Arc<str>>,
    method: Value,
    generation: u64,
}

#[derive(Default)]
struct Allocations {
    depth: usize,
    entries: HashMap<Value, Allocation>,
    names: HashSet<Arc<str>>,
}
impl Allocations {
    fn name(&mut self, s: String) -> Arc<str> {
        if let Some(name) = self.names.get(s.as_str()) {
            return name.clone();
        }
        let name: Arc<str> = s.into();
        self.names.insert(name.clone());
        name
    }
}

static ALLOCATIONS: LazyLock<Mutex<Allocations>> = LazyLock::new(Mutex::default);
static ALLOC_WT: jdruby_gc::WeakTable = jdruby_gc::WeakTable::new();
// A weak callback runs once per collection. Avoid locking the metadata
// table on young collections once all recorded objects are old.
static GENERATION: AtomicU64 = AtomicU64::new(0);
fn allocations() -> MutexGuard<'static, Allocations> {
    ALLOCATIONS.lock().unwrap_or_else(|e| e.into_inner())
}
unsafe fn allocations_weak(cx: &jdruby_gc::WeakCtx) {
    GENERATION.fetch_add(1, Ordering::Relaxed);
    if cx.skip(&ALLOC_WT) {
        return;
    }
    let mut table = allocations();
    let mut moved = Vec::new();
    table.entries.retain(|&obj, site| {
        if !cx.is_alive(obj) {
            return false;
        }
        let new = cx.forwarded(obj);
        if new != obj {
            moved.push((new, site.clone()));
        }
        new == obj
    });
    table.entries.extend(moved);
    table.names.retain(|name| Arc::strong_count(name) > 1);
    cx.done(&ALLOC_WT);
}

// The object has only a header here. Read the active method and source
// location synchronously, without running Ruby or touching its payload.
fn record_allocation(obj: Value) {
    if !visible(obj) {
        return;
    }
    let th = main_thread();
    let (file, line) = current_location(th);
    let mut class = None;
    let mut method = Value::NIL;
    let frame = th.frame();
    if !frame.is_null() {
        let me = unsafe { (*frame).data };
        if is_internal(me, INT_ME) {
            let me = rme(me);
            if me.name.is_static_sym() {
                method = me.name;
            }
            if is_class_or_module(me.owner) && !is_frozen(me.owner) {
                class = class_name_opt(me.owner);
            }
        }
    }
    let mut table = allocations();
    let site = Allocation { file: table.name(file), line, class: class.map(|s| table.name(s)), method, generation: GENERATION.load(Ordering::Relaxed) };
    table.entries.insert(obj, site);
    ALLOC_WT.touch();
}

fn start() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        let stats = jdruby_gc::stats();
        GENERATION.store(stats.young_collections + stats.full_collections, Ordering::Relaxed);
        jdruby_gc::add_weak_callback(allocations_weak);
    });
    let mut table = allocations();
    table.depth += 1;
    if table.depth == 1 {
        drop(table);
        trace_allocations_set(true);
        jdruby_gc::allocstats::set_allocation_hook(Some(record_allocation));
    }
}
fn stop() {
    let mut table = allocations();
    if table.depth > 0 {
        table.depth -= 1;
        if table.depth == 0 {
            drop(table);
            jdruby_gc::allocstats::set_allocation_hook(None);
            trace_allocations_set(false);
        }
    }
}
fn allocation(obj: Value) -> Option<Allocation> {
    allocations().entries.get(&obj).cloned()
}

fn quoted(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\0'..='\u{1f}' | '\u{7f}' => write!(out, "\\u{:04x}", c as u32).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
}

fn dump_string(out: &mut String, obj: Value) {
    let enc = str_enc(obj);
    let encoding = crate::string::enc_info(enc);
    if is_frozen(obj) && is_fstring(obj) {
        out.push_str(", \"fstring\":true");
    }
    if hdr(obj).flags & (FL_CHILLED | FL_CHILLED_SYM) != 0 {
        out.push_str(", \"chilled\":true");
    }
    let s = &rstr(obj).s;
    let ascii = encoding.ascii && s.is_ascii();
    if s.is_shared() {
        out.push_str(", \"shared\":true");
    } else {
        if s.is_inline() {
            out.push_str(", \"embedded\":true");
        } else if s.capacity() != s.len() {
            write!(out, ", \"capacity\":{}", s.capacity()).unwrap();
        }
        write!(out, ", \"bytesize\":{}", s.len()).unwrap();
        if ascii && !s.is_empty() {
            out.push_str(", \"value\":");
            quoted(out, std::str::from_utf8(s).unwrap());
        }
    }
    if enc != ENC_BINARY {
        out.push_str(", \"encoding\":");
        quoted(out, encoding.name);
    }
    if ascii {
        out.push_str(", \"coderange\":\"7bit\"");
    } else if crate::string::enc_valid(s, enc) {
        out.push_str(", \"coderange\":\"valid\"");
    } else {
        out.push_str(", \"coderange\":\"broken\", \"broken\":true");
    }
}

fn dump_object(th: &mut Thread, out: &mut String, obj: Value, since: Option<usize>) -> R<()> {
    if !obj.is_heap() {
        match obj {
            Value::TRUE => out.push_str("true"),
            Value::FALSE => out.push_str("false"),
            Value::NIL => out.push_str("null"),
            v if v.is_fixnum() => write!(out, "{}", v.as_fixnum()).unwrap(),
            v if v.is_flonum() => out.push_str(&String::from_utf8_lossy(&crate::format::sprintf(th, b"%#g", &[v])?)),
            v if v.is_static_sym() => {
                out.push_str("{\"type\":\"SYMBOL\", \"value\":");
                quoted(out, sym_str(v));
                out.push('}');
            }
            _ => out.push_str("{}"),
        }
        return Ok(());
    }
    let site = allocation(obj);
    if let Some(generation) = since {
        if site.as_ref().is_none_or(|i| i.generation < generation as u64) {
            return Ok(());
        }
    }
    let (slot, size) = layout(th, obj)?;
    let ty = ruby_type(obj);
    let klass = class_of(obj);
    write!(out, "{{\"address\":\"{:#x}\", \"type\":\"{ty}\", \"slot_size\":{slot}, \"class\":\"{:#x}\"", obj.0, klass.0).unwrap();
    if is_frozen(obj) {
        out.push_str(", \"frozen\":true");
    }
    match ty {
        "STRING" => dump_string(out, obj),
        "ARRAY" => {
            write!(out, ", \"length\":{}", ary_len(obj)).unwrap();
            if !ary_is_sparse(obj) {
                let a = ary_ref(obj);
                if a.is_inline() {
                    out.push_str(", \"embedded\":true");
                } else if a.is_shared() {
                    out.push_str(", \"shared\":true");
                }
            }
        }
        "HASH" => {
            write!(out, ", \"size\":{}", hash_len(obj)).unwrap();
            let default = rhash(obj).h.default_proc;
            if default.is_heap() {
                write!(out, ", \"default\":\"{:#x}\"", default.0).unwrap();
            }
        }
        "CLASS" | "MODULE" => {
            let d = cdata(obj);
            if let Some(name) = &d.name {
                out.push_str(", \"name\":");
                quoted(out, name);
            }
            if d.superclass.is_heap() {
                write!(out, ", \"superclass\":\"{:#x}\"", d.superclass.0).unwrap();
            }
            if d.singleton {
                out.push_str(", \"singleton\":true");
            }
        }
        "OBJECT" => write!(out, ", \"ivars\":{}", ivar_list(obj).len()).unwrap(),
        "FILE" => {
            if let Some(io) = typed::<crate::io::Io>(obj) {
                write!(out, ", \"fd\":{}", io.fd).unwrap();
            }
        }
        "DATA" if is_kind(obj, Kind::Data) => {
            if let Some(name) = call_opt(th, vm().c.object_space, intern("__jd_struct_name"), &[obj])?.filter(|&v| is_string(v)) {
                out.push_str(", \"struct\":");
                quoted(out, &str_lossy(name));
            }
        }
        "DATA" if is_kind(obj, Kind::Struct) => {
            if let Some((name, _)) = crate::weakmap::map_info(obj) {
                out.push_str(", \"struct\":");
                quoted(out, name);
            }
        }
        "FLOAT" => {
            out.push_str(", \"value\":");
            quoted(out, &String::from_utf8_lossy(&crate::format::sprintf(th, b"%#g", &[obj])?));
        }
        _ => {}
    }
    let mut any = false;
    visit_references(obj, |v| {
        if v != klass {
            out.push_str(if any { ", " } else { ", \"references\":[" });
            write!(out, "\"{:#x}\"", v.0).unwrap();
            any = true;
        }
    });
    if any {
        out.push(']');
    }
    if let Some(i) = site {
        out.push_str(", \"file\":");
        quoted(out, &i.file);
        write!(out, ", \"line\":{}, \"generation\":{}", i.line, i.generation).unwrap();
        if i.method.is_static_sym() {
            out.push_str(", \"method\":");
            quoted(out, sym_str(i.method));
        }
    }
    writeln!(out, ", \"memsize\":{size}}}").unwrap();
    Ok(())
}

fn write_chunk(th: &mut Thread, target: Value, out: &mut String, last: bool) -> R {
    if is_string(target) {
        check_frozen(th, target)?;
        str_bytes(target).extend_from_slice(out.as_bytes());
    } else {
        if !out.is_empty() {
            call_str(th, target, "write", &[str_from(&*out)])?;
        }
        if last {
            call_str(th, target, "flush", &[])?;
        }
    }
    out.clear();
    Ok(target)
}

fn dump(th: &mut Thread, _: Value, a: &[Value], _: Value) -> R {
    let mut out = String::new();
    dump_object(th, &mut out, a[0], None)?;
    write_chunk(th, a[1], &mut out, true)
}

fn dump_all(th: &mut Thread, _: Value, a: &[Value], _: Value) -> R {
    let target = a[0];
    let since = if a[2].truthy() { Some(expect_usize(th, a[2])?) } else { None };
    if a[3].truthy() {
        expect_usize(th, a[3])?;
    }
    // JDGC's heap walk exposes allocated objects. Keep the entire snapshot
    // rooted while writing chunks to a caller's IO, which may itself run Ruby.
    let _g = root_scope();
    root(target);
    let snapshot = heap_objects(visible);
    let mut out = String::with_capacity(65536);
    if since.unwrap_or(0) == 0 {
        for (name, values) in root_groups() {
            if values.is_empty() {
                continue;
            }
            write!(out, "{{\"type\":\"ROOT\", \"root\":\"{name}\", \"references\":[").unwrap();
            for (i, value) in values.into_iter().enumerate() {
                if i != 0 {
                    out.push_str(", ");
                }
                write!(out, "\"{:#x}\"", value.0).unwrap();
            }
            out.push_str("]}\n");
        }
    }
    for obj in snapshot {
        if obj != target || !is_string(obj) {
            dump_object(th, &mut out, obj, since)?;
        }
        if out.len() >= 65536 {
            write_chunk(th, target, &mut out, false)?;
        }
    }
    write_chunk(th, target, &mut out, true)
}

fn init_tracing(os: Value) {
    for name in ["trace_object_allocations_start", "trace_object_allocations_debug_start"] {
        def_mf(os, name, 0, |_, _, _, _| {
            start();
            Ok(Value::NIL)
        });
    }
    def_mf(os, "trace_object_allocations_stop", 0, |_, _, _, _| {
        stop();
        Ok(Value::NIL)
    });
    def_mf(os, "trace_object_allocations_clear", 0, |_, _, _, _| {
        let mut table = allocations();
        table.entries = HashMap::new();
        table.names = HashSet::new();
        Ok(Value::NIL)
    });
    def_mf(os, "trace_object_allocations", 0, |th, _, _, b| {
        start();
        let result = yield1(th, b, Value::NIL);
        stop();
        result
    });
    def_mf(os, "allocation_sourcefile", 1, |_, _, a, _| Ok(allocation(a[0]).map_or(Value::NIL, |i| str_from(&*i.file))));
    def_mf(os, "allocation_sourceline", 1, |_, _, a, _| Ok(allocation(a[0]).map_or(Value::NIL, |i| fix(i.line as i64))));
    def_mf(os, "allocation_generation", 1, |_, _, a, _| Ok(allocation(a[0]).map_or(Value::NIL, |i| fix(i.generation as i64))));
    def_mf(os, "allocation_class_path", 1, |_, _, a, _| Ok(allocation(a[0]).and_then(|i| i.class).map_or(Value::NIL, |c| str_from(&*c))));
    def_mf(os, "allocation_method_id", 1, |_, _, a, _| Ok(allocation(a[0]).map_or(Value::NIL, |i| i.method)));
}
