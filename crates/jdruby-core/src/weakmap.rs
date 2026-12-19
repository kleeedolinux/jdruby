//! ObjectSpace::WeakMap and ObjectSpace::WeakKeyMap.
//!
//! WeakMap has weak keys and values (compat3; was a strong Hash, so WeakRef
//! never died: dry-struct's compile_spec looped forever waiting for a reclaimed struct).
//!
//! Entries are not traced. After each collection a weak callback drops every entry whose
//! key or value died and rewrites the addresses of evacuated survivors. Keys compare by
//! identity (as in CRuby). The table is keyed by the key's bits, so it is rebuilt when
//! the collector moved a key. WeakKeyMap traces its values and indexes its weak keys
//! by Ruby hash code, so evacuation does not change the index.
use crate::util::*;
use jdruby_runtime::*;
use std::collections::HashMap;
use std::mem::size_of;

// Both tables own boxed payloads. Keep weak handles to their Ruby owners so
// GC can discard a dead map without ever opening its payload. Register only
// after the first insertion, and stop watching a map once it is empty.
static MAPS: std::sync::Mutex<Vec<Value>> = std::sync::Mutex::new(Vec::new());
static MAPS_WT: jdruby_gc::WeakTable = jdruby_gc::WeakTable::new();
fn register_map(owner: Value, registered: &mut bool, key: Value, value: Value) {
    if !*registered {
        static REGISTER: std::sync::Once = std::sync::Once::new();
        REGISTER.call_once(|| jdruby_gc::add_weak_callback(maps_weak));
        MAPS.lock().unwrap_or_else(|e| e.into_inner()).push(owner);
        *registered = true;
        MAPS_WT.touch_if_young(owner);
    }
    MAPS_WT.touch_if_young(key);
    wb(owner, key);
    wb(owner, value);
}
unsafe fn maps_weak(cx: &jdruby_gc::WeakCtx) {
    if cx.skip(&MAPS_WT) {
        return;
    }
    MAPS.lock().unwrap_or_else(|e| e.into_inner()).retain_mut(|owner| {
        if !cx.is_alive(*owner) {
            return false;
        }
        *owner = cx.forwarded(*owner);
        // Only boxed maps register. Avoid typed()'s mutator write barrier
        // here. The world is stopped and no strong edge is added.
        let payload: &mut dyn std::any::Any = rtyped(*owner).p.as_deref_mut().unwrap();
        if let Some(map) = payload.downcast_mut::<WMap>() {
            map.sweep(cx);
            map.registered = !map.m.is_empty();
            map.registered
        } else {
            let map = payload.downcast_mut::<WeakKeyMap>().unwrap();
            map.sweep(cx);
            map.registered = !map.buckets.is_empty();
            map.registered
        }
    });
    cx.done(&MAPS_WT);
}

#[derive(Default)]
pub struct WMap {
    /// key bits -> (key, value), both weak
    pub m: HashMap<u64, (Value, Value)>,
    /// insertion order of keys (CRuby iterates in insertion order)
    pub order: Vec<u64>,
    registered: bool,
}
impl Payload for WMap {
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        Some(Box::<WMap>::default())
    }
}
impl WMap {
    fn sweep(&mut self, cx: &jdruby_gc::WeakCtx) {
        let mut moved = false;
        self.m.retain(|_, (k, v)| {
            if !cx.is_alive(*k) || !cx.is_alive(*v) {
                return false;
            }
            let (nk, nv) = (cx.forwarded(*k), cx.forwarded(*v));
            moved |= nk != *k;
            *k = nk;
            *v = nv;
            true
        });
        if self.order.len() != self.m.len() {
            self.order.retain(|bits| self.m.contains_key(bits));
        }
        if moved {
            let old = std::mem::take(&mut self.m);
            self.m.reserve(old.len());
            for bits in &mut self.order {
                let (k, v) = old[&*bits];
                *bits = k.0;
                self.m.insert(k.0, (k, v));
            }
        }
    }
}
fn wm(th: &mut Thread, s: Value) -> R<&'static mut WMap> {
    match typed::<WMap>(s) {
        Some(w) => Ok(w),
        None => Err(th.type_error("wrong argument type (expected ObjectSpace::WeakMap)")),
    }
}
/// Keep weak entries alive through Array allocation, iteration, or inspect.
fn live(w: &WMap, _scope: &RootScope) -> Vec<(Value, Value)> {
    let pairs: Vec<_> = w.order.iter().filter_map(|kb| w.m.get(kb).copied()).collect();
    root_pairs(&pairs);
    pairs
}
pub fn init() {
    let os = vm().c.object_space;
    let c = define_class_under(os, "WeakMap", vm().c.object);
    include_module(main_thread(), c, vm().c.enumerable).ok();
    cdata(c).alloc = Some(|_, c| Ok(typed_new(c, Kind::Struct, Box::<WMap>::default())));
    def(c, "[]=", 2, |th, s, a, _| {
        let w = wm(th, s)?;
        if w.m.insert(a[0].0, (a[0], a[1])).is_none() {
            w.order.push(a[0].0);
        }
        register_map(s, &mut w.registered, a[0], a[1]);
        MAPS_WT.touch_if_young(a[1]);
        Ok(Value::NIL)
    });
    def(c, "[]", 1, |th, s, a, _| Ok(wm(th, s)?.m.get(&a[0].0).map_or(Value::NIL, |e| e.1)));
    def(c, "include?", 1, |th, s, a, _| Ok(bool_v(wm(th, s)?.m.contains_key(&a[0].0))));
    def_alias(c, "key?", "include?");
    def_alias(c, "member?", "include?");
    def(c, "size", 0, |th, s, _, _| Ok(fix(wm(th, s)?.m.len() as i64)));
    def_alias(c, "length", "size");
    def(c, "keys", 0, |th, s, _, _| {
        let scope = root_scope();
        Ok(ary_new(live(wm(th, s)?, &scope).into_iter().map(|e| e.0).collect()))
    });
    def(c, "values", 0, |th, s, _, _| {
        let scope = root_scope();
        Ok(ary_new(live(wm(th, s)?, &scope).into_iter().map(|e| e.1).collect()))
    });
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
        let scope = root_scope();
        for (k, v) in live(wm(th, s)?, &scope) {
            f(th, b, k, v)?;
        }
        Ok(s)
    }
    def(c, "each", 0, |th, s, _, b| each_with(th, s, b, |th, b, k, v| yield_(th, b, &[k, v])));
    def_alias(c, "each_pair", "each");
    def(c, "each_key", 0, |th, s, _, b| each_with(th, s, b, |th, b, k, _| yield1(th, b, k)));
    def(c, "each_value", 0, |th, s, _, b| each_with(th, s, b, |th, b, _, v| yield1(th, b, v)));
    def(c, "inspect", 0, |th, s, _, _| {
        // weakmap.c wmap_inspect: "#<ObjectSpace::WeakMap:0x...: k => v, ...>", heap objects
        // shown as rb_any_to_s, immediates with #inspect
        let scope = root_scope();
        let snap = live(wm(th, s)?, &scope);
        let mut out = format!("#<{}:{}", class_name(obj_class(s)), addr_str(s));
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

/// WeakKeyMap stores the exact key supplied by Ruby, including mutable strings.
/// Only the values are strong edges, also when a value itself refers to its key.
#[derive(Default)]
struct WeakKeyMap {
    buckets: HashMap<u64, Vec<(Value, Value)>>,
    registered: bool,
}
impl Payload for WeakKeyMap {
    fn trace(&mut self, v: &mut jdruby_gc::Visitor) {
        for bucket in self.buckets.values_mut() {
            for (_, value) in bucket {
                v.visit_slot(value);
            }
        }
    }
    fn clone_payload(&self) -> Option<Box<dyn Payload>> {
        // The typed-data allocator gives dup and clone an empty table.
        Some(Box::<WeakKeyMap>::default())
    }
}
pub(crate) fn visit_strong_values(s: Value, visit: &mut impl FnMut(Value)) {
    if let Some(map) = typed::<WeakKeyMap>(s) {
        for &(_, value) in map.buckets.values().flatten() {
            visit(value);
        }
    }
}

/// Native storage owned by the boxed payload, excluding the Ruby slot and
/// referenced Ruby objects. HashMap capacity excludes control bytes and padding.
pub(crate) fn map_info(s: Value) -> Option<(&'static str, usize)> {
    if let Some(map) = typed::<WMap>(s) {
        let entries = map.m.capacity() * size_of::<(u64, (Value, Value))>();
        let order = map.order.capacity() * size_of::<u64>();
        return Some(("weakmap", size_of::<WMap>() + entries + order));
    }
    let map = typed::<WeakKeyMap>(s)?;
    let buckets = map.buckets.capacity() * size_of::<(u64, Vec<(Value, Value)>)>();
    let pairs = map.buckets.values().map(Vec::capacity).sum::<usize>() * size_of::<(Value, Value)>();
    Some(("weakkeymap", size_of::<WeakKeyMap>() + buckets + pairs))
}

impl WeakKeyMap {
    fn sweep(&mut self, cx: &jdruby_gc::WeakCtx) {
        self.buckets.retain(|_, bucket| {
            bucket.retain_mut(|(key, _)| {
                if !cx.is_alive(*key) {
                    return false;
                }
                *key = cx.forwarded(*key);
                true
            });
            !bucket.is_empty()
        });
    }
}

fn key_map(th: &mut Thread, s: Value) -> R<&'static mut WeakKeyMap> {
    typed::<WeakKeyMap>(s).ok_or_else(|| th.type_error("wrong argument type (expected ObjectSpace::WeakKeyMap)"))
}

fn weak_key_hash(th: &mut Thread, key: Value) -> R<u64> {
    // rb_any_hash handles String (including subclasses) and immediate
    // types internally. Other keys must implement hash, even BasicObject.
    if !key.is_heap() || is_string(key) || is_bignum(key) || is_float(key) {
        return key_hash(th, key, false);
    }
    let hash = crate::array::exec_recursive(key, Value::NIL, 44, Value::fixnum(0), || call(th, key, sym::HASH, &[]))?;
    let hash = expect_integer(th, hash)?;
    let bits = if hash.is_fixnum() {
        hash.as_fixnum() as u64
    } else {
        // obj_any_hash keeps the low word of a Bignum's magnitude, with
        // its sign extended from the Fixnum sign bit.
        let low = rbig(hash).n.iter_u64_digits().next().unwrap_or(0);
        if int_is_neg(hash) {
            low | FIXNUM_MIN as u64
        } else {
            low & FIXNUM_MAX as u64
        }
    };
    // any_hash sign-extends all non-positive words, including zero.
    Ok(if bits == 0 { FIXNUM_MIN as u64 } else { bits })
}

/// Ruby can collect, delete keys, or change values during either call. Root
/// just the current candidate and re-read its bucket after calling eql?.
fn key_slot(th: &mut Thread, s: Value, key: Value) -> R<(u64, Option<usize>)> {
    let _g = root_scope();
    root(s);
    root(key);
    let hash = weak_key_hash(th, key)?;
    // A comparison can append an unlimited number of colliding keys. Visit
    // at most the number present after hash returned, as in an st_table probe.
    let count = key_map(th, s)?.buckets.get(&hash).map_or(0, Vec::len);
    let mut i = 0;
    for _ in 0..count {
        let Some(&(stored, _)) = key_map(th, s)?.buckets.get(&hash).and_then(|b| b.get(i)) else {
            return Ok((hash, None));
        };
        if stored == key {
            return Ok((hash, Some(i)));
        }
        if is_string(key) && is_string(stored) && class_of(key) == vm().c.string && class_of(stored) == vm().c.string {
            if rstr(key).s == rstr(stored).s && crate::string::str_compat(key, stored).is_some() {
                return Ok((hash, Some(i)));
            }
            i += 1;
            continue;
        }
        let _candidate = root_scope();
        root(stored);
        let equal = call(th, key, sym::EQL, &[stored])?.truthy();
        let Some(bucket) = key_map(th, s)?.buckets.get(&hash) else {
            return Ok((hash, None));
        };
        if bucket.get(i).map(|e| e.0) != Some(stored) {
            let Some(j) = bucket.iter().position(|e| e.0 == stored) else {
                continue;
            };
            i = j;
        }
        if equal {
            return Ok((hash, Some(i)));
        }
        i += 1;
    }
    Ok((hash, None))
}

fn key_pair(th: &mut Thread, s: Value, key: Value) -> R<Option<(Value, Value)>> {
    let (hash, slot) = key_slot(th, s, key)?;
    let map = key_map(th, s)?;
    Ok(slot.map(|i| map.buckets[&hash][i]))
}

pub fn init_weak_key_map(os: Value) {
    let c = define_class_under(os, "WeakKeyMap", vm().c.object);
    cdata(c).alloc = Some(|_, c| Ok(typed_new(c, Kind::Struct, Box::<WeakKeyMap>::default())));
    def(c, "[]=", 2, |th, s, a, _| {
        let (key, value) = (a[0], a[1]);
        if !key.is_heap() || is_bignum(key) || is_float(key) || is_kind(key, Kind::Symbol) {
            return Err(th.arg_error("WeakKeyMap keys must be garbage collectable"));
        }
        let _g = root_scope();
        root(value);
        let (hash, slot) = key_slot(th, s, key)?;
        let map = key_map(th, s)?;
        let bucket = map.buckets.entry(hash).or_insert_with(|| Vec::with_capacity(1));
        match slot {
            // CRuby's wkmap_aset_replace replaces the weak key as well.
            Some(i) => bucket[i] = (key, value),
            None => bucket.push((key, value)),
        }
        register_map(s, &mut map.registered, key, value);
        Ok(value)
    });
    def(c, "[]", 1, |th, s, a, _| Ok(key_pair(th, s, a[0])?.map_or(Value::NIL, |e| e.1)));
    def(c, "key?", 1, |th, s, a, _| Ok(bool_v(key_pair(th, s, a[0])?.is_some())));
    def(c, "getkey", 1, |th, s, a, _| Ok(key_pair(th, s, a[0])?.map_or(Value::NIL, |e| e.0)));
    def(c, "delete", 1, |th, s, a, b| {
        let (hash, slot) = key_slot(th, s, a[0])?;
        if let Some(i) = slot {
            let map = key_map(th, s)?;
            let bucket = map.buckets.get_mut(&hash).unwrap();
            let value = bucket.remove(i).1;
            if bucket.is_empty() {
                map.buckets.remove(&hash);
            }
            Ok(value)
        } else if b.truthy() {
            yield1(th, b, a[0])
        } else {
            Ok(Value::NIL)
        }
    });
    def(c, "clear", 0, |th, s, _, _| {
        key_map(th, s)?.buckets.clear();
        Ok(s)
    });
    def(c, "inspect", 0, |th, s, _, _| {
        let size: usize = key_map(th, s)?.buckets.values().map(Vec::len).sum();
        Ok(str_from(format!("#<{}:{} size={}>", class_name(obj_class(s)), addr_str(s), size)))
    });
}
