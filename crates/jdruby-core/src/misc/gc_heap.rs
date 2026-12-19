//! GC.stat_heap follows the order of stat_one_heap in Ruby's default GC.
//! Snapshot the counters once. A supplied Hash can run Ruby in its default
//! proc, so no heap lock may be held while filling it.
use crate::util::{arg, usz};
use jdruby_runtime::*;

const POOLS: usize = 5;
const KEYS: [&str; 11] = [
    "slot_size",
    "heap_live_slots",
    "heap_free_slots",
    "heap_final_slots",
    "heap_eden_pages",
    "heap_eden_slots",
    "total_allocated_pages",
    "force_major_gc_count",
    "force_incremental_marking_finish_count",
    "total_allocated_objects",
    "total_freed_objects",
];

type HeapValues = [u64; KEYS.len()];

fn heap_values() -> [HeapValues; POOLS] {
    // Each JDGC block can host multiple size classes. Free space is
    // shared across all of them and has no per-class slot reservation.
    let stats = jdruby_gc::stats_by_size();
    std::array::from_fn(|i| {
        let pool = stats[i];
        let mut values = [0; KEYS.len()];
        values[0] = 40 << i;
        values[1] = pool.live;
        values[4] = pool.blocks;
        values[5] = pool.live;
        values[6] = pool.total_blocks;
        values[9] = pool.live + pool.freed;
        values[10] = pool.freed;
        values
    })
}

fn index(th: &mut Thread, id: Value) -> R<usize> {
    // gc_stat_heap requires a Fixnum, then uses FIX2INT before checking
    // the pool count. It does not call to_int or truncate floats.
    let value = id.as_fixnum();
    if i32::try_from(value).is_err() {
        let side = if value < 0 { "small" } else { "big" };
        return Err(th.range_error(format!("integer {value} too {side} to convert to 'int'")));
    }
    if !(0..POOLS as i64).contains(&value) {
        return Err(th.arg_error("size pool index out of range"));
    }
    Ok(value as usize)
}

fn fill(th: &mut Thread, hash: Value, values: &HeapValues) -> R {
    // An entry supplied by the user (or a default proc) need not be a
    // Hash. Validate it before handing it to the native Hash routines.
    if !is_hash(hash) {
        return Err(th.type_error("non-hash given"));
    }
    for (key, &value) in KEYS.iter().zip(values) {
        hash_set(th, hash, intern(key), int_from_i128(value.into()))?;
    }
    Ok(hash)
}

pub(super) fn stat_heap(th: &mut Thread, _: Value, args: &[Value], _: Value) -> R {
    check_args(th, args, 0, 2)?;
    let id = arg(args, 0);
    let target = arg(args, 1);
    let _scope = root_scope();
    if id.is_nil() {
        let all = root(match target {
            Value::NIL => hash_new(),
            h if is_hash(h) => h,
            _ => return Err(th.type_error("non-hash given")),
        });
        for (i, values) in heap_values().iter().enumerate() {
            let key = usz(i);
            let mut child = hash_aref(th, all, key)?;
            if child.is_nil() {
                child = root(hash_new());
                hash_set(th, all, key, child)?;
            } else {
                root(child);
            }
            fill(th, child, values)?;
        }
        return Ok(all);
    }
    if !id.is_fixnum() {
        return Err(th.type_error("heap_name must be nil or an Integer"));
    }
    if is_symbol(target) {
        let i = index(th, id)?;
        let Some(field) = KEYS.iter().position(|&name| target == intern(name)) else {
            return Err(th.arg_error(format!("unknown key: {}", sym_str(target))));
        };
        if field == 0 {
            return Ok(usz(40 << i));
        }
        return Ok(int_from_i128(heap_values()[i][field].into()));
    }
    let hash = root(match target {
        Value::NIL => hash_new(),
        h if is_hash(h) => h,
        _ => return Err(th.type_error("non-hash or symbol given")),
    });
    let i = index(th, id)?;
    fill(th, hash, &heap_values()[i])
}
