//! ObjectSpace::WeakMap with weak keys and values (compat3; was a strong Hash, so WeakRef
//! never died: dry-struct's compile_spec looped forever waiting for a reclaimed struct).
//!
//! Entries are not traced. After each collection a weak callback drops every entry whose
//! key or value died and rewrites the addresses of evacuated survivors. Keys compare by
//! identity (as in CRuby). The table is keyed by the key's bits, so it is rebuilt when
//! the collector moved a key.
use crate::util::*;
use jdruby_runtime::*;
use std::collections::HashMap;

pub struct WMap {
    /// key bits -> (key, value), both weak
    pub m: HashMap<u64, (Value, Value)>,
    /// insertion order of keys (CRuby iterates in insertion order)
    pub order: Vec<u64>,
}
impl Payload for WMap {}
impl Drop for WMap {
    fn drop(&mut self) {
        let me = self as *mut WMap as usize;
        lock_maps().retain(|&p| p != me);
    }
}
static MAPS: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());
fn lock_maps() -> std::sync::MutexGuard<'static, Vec<usize>> {
    MAPS.lock().unwrap_or_else(|e| e.into_inner())
}
/// gcx5: young-entry state of all WeakMaps together.
static WMAP_WT: jdruby_gc::WeakTable = jdruby_gc::WeakTable::new();
unsafe fn wmap_weak(cx: &jdruby_gc::WeakCtx) {
    if cx.skip(&WMAP_WT) {
        return;
    }
    wmap_walk(cx);
    cx.done(&WMAP_WT);
}
unsafe fn wmap_walk(cx: &jdruby_gc::WeakCtx) {
    let maps: Vec<usize> = lock_maps().clone();
    for p in maps {
        let w = &mut *(p as *mut WMap);
        let mut moved = false;
        let mut dead = false;
        for (_, (k, v)) in w.m.iter_mut() {
            if !cx.is_alive(*k) || !cx.is_alive(*v) {
                *k = Value::UNDEF;
                dead = true;
                continue;
            }
            let (nk, nv) = (cx.forwarded(*k), cx.forwarded(*v));
            moved |= nk != *k;
            *k = nk;
            *v = nv;
        }
        if dead || moved {
            let old: Vec<u64> = std::mem::take(&mut w.order);
            let mut m = HashMap::with_capacity(w.m.len());
            for kb in old {
                if let Some((k, v)) = w.m.get(&kb).copied() {
                    if !k.is_undef() {
                        m.insert(k.0, (k, v));
                        w.order.push(k.0);
                    }
                }
            }
            w.m = m;
        }
    }
}
fn wm(th: &mut Thread, s: Value) -> R<&'static mut WMap> {
    match typed::<WMap>(s) {
        Some(w) => Ok(w),
        None => Err(th.type_error("wrong argument type (expected ObjectSpace::WeakMap)")),
    }
}
fn live(w: &WMap) -> Vec<(Value, Value)> {
    w.order.iter().filter_map(|kb| w.m.get(kb).copied()).collect()
}
pub fn init() {
    jdruby_gc::add_weak_callback(wmap_weak);
    let os = vm().c.object_space;
    let c = define_class_under(os, "WeakMap", vm().c.object);
    include_module(main_thread(), c, vm().c.enumerable).ok();
    cdata(c).alloc = Some(|_, c| {
        let b = Box::new(WMap { m: HashMap::new(), order: Vec::new() });
        let p = &*b as *const WMap as usize;
        let v = typed_new(c, Kind::Struct, b);
        lock_maps().push(p);
        Ok(v)
    });
    def(c, "[]=", 2, |th, s, a, _| {
        let w = wm(th, s)?;
        WMAP_WT.touch();
        if w.m.insert(a[0].0, (a[0], a[1])).is_none() {
            w.order.push(a[0].0);
        }
        Ok(a[1])
    });
    def(c, "[]", 1, |th, s, a, _| Ok(wm(th, s)?.m.get(&a[0].0).map_or(Value::NIL, |e| e.1)));
    for n in ["key?", "include?", "member?"] {
        def(c, n, 1, |th, s, a, _| Ok(bool_v(wm(th, s)?.m.contains_key(&a[0].0))));
    }
    def(c, "size", 0, |th, s, _, _| Ok(fix(wm(th, s)?.m.len() as i64)));
    def(c, "length", 0, |th, s, _, _| Ok(fix(wm(th, s)?.m.len() as i64)));
    def(c, "keys", 0, |th, s, _, _| Ok(ary_new(live(wm(th, s)?).into_iter().map(|e| e.0).collect())));
    def(c, "values", 0, |th, s, _, _| Ok(ary_new(live(wm(th, s)?).into_iter().map(|e| e.1).collect())));
    def(c, "delete", 1, |th, s, a, b| {
        let w = wm(th, s)?;
        match w.m.remove(&a[0].0) {
            Some((_, v)) => {
                w.order.retain(|&k| k != a[0].0);
                Ok(v)
            }
            None if b.truthy() => yield1(th, b, a[0]),
            None => Ok(Value::NIL),
        }
    });
    // iteration works on a rooted snapshot (the block may allocate and collect)
    fn each_with(th: &mut Thread, s: Value, b: Value, f: fn(&mut Thread, Value, Value, Value) -> R) -> R {
        if b.is_nil() && !wm(th, s)?.m.is_empty() {
            return Err(th.raise(vm().c.local_jump_error, "no block given"));
        }
        let snap = live(wm(th, s)?);
        let _g = root_scope();
        for &(k, v) in &snap {
            root(k);
            root(v);
        }
        for (k, v) in snap {
            f(th, b, k, v)?;
        }
        Ok(s)
    }
    def(c, "each", 0, |th, s, _, b| each_with(th, s, b, |th, b, k, v| yield_(th, b, &[k, v])));
    def(c, "each_pair", 0, |th, s, _, b| each_with(th, s, b, |th, b, k, v| yield_(th, b, &[k, v])));
    def(c, "each_key", 0, |th, s, _, b| each_with(th, s, b, |th, b, k, _| yield1(th, b, k)));
    def(c, "each_value", 0, |th, s, _, b| each_with(th, s, b, |th, b, _, v| yield1(th, b, v)));
    def(c, "inspect", 0, |th, s, _, _| {
        // gc.c wmap_inspect: "#<ObjectSpace::WeakMap:0x...: k => v, ...>", heap objects
        // shown as rb_any_to_s, immediates with #inspect
        let snap = live(wm(th, s)?);
        let mut out = format!("#<ObjectSpace::WeakMap:0x{:016x}", s.0);
        for (i, (k, v)) in snap.into_iter().enumerate() {
            out.push_str(if i == 0 { ": " } else { ", " });
            for (j, x) in [k, v].into_iter().enumerate() {
                if j == 1 {
                    out.push_str(" => ");
                }
                let t = if x.is_heap() { any_to_s(x) } else { inspect_str(th, x)? };
                out.push_str(&t);
            }
        }
        out.push('>');
        Ok(str_from(out))
    });
}
