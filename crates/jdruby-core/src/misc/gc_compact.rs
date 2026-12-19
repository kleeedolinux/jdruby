//! GC compaction requests use JDGC's normal full collection policy. Ruby
//! options must never enable experimental object evacuation.
use super::{fin, gc_keywords};
use crate::util::bool_v;
use jdruby_runtime::*;
use std::sync::atomic::{AtomicBool, Ordering};

// Remember Ruby's requested policy independently of the collector's
// ability to evacuate objects. A normal JDGC cycle is non-moving.
static AUTO_COMPACT: AtomicBool = AtomicBool::new(false);

fn latest(th: &mut Thread) -> R {
    // Ruby omits all types with a zero count. JDGC exposes no per-type
    // relocation data. Do not attribute its aggregate counters to a type.
    let _scope = root_scope();
    let result = root(hash_new());
    for key in ["considered", "moved", "moved_up", "moved_down"] {
        let values = root(hash_new());
        hash_set(th, result, intern(key), values)?;
    }
    Ok(result)
}

fn collect(th: &mut Thread) -> R<()> {
    jdruby_gc::collect(true);
    fin::run_pending(th)
}

fn compact(th: &mut Thread, _: Value, _: &[Value], _: Value) -> R {
    collect(th)?;
    latest(th)
}

fn verify(th: &mut Thread, _: Value, args: &[Value], _: Value) -> R {
    // CRuby accepts arbitrary values for the three compactor hints.
    // They do not apply to the layout of a non-moving collection.
    gc_keywords(th, args, ["toward", "double_heap", "expand_heap"])?;
    // Ruby runs deferred finalizers after both full collections. A
    // finalizer from the first one can change the live graph being checked.
    collect(th)?;
    jdruby_gc::collect_verified().map_err(|err| th.runtime_error(err))?;
    fin::run_pending(th)?;
    latest(th)
}

pub(super) fn install(gc: Value) {
    def_s(gc, "auto_compact", 0, |_, _, _, _| Ok(bool_v(AUTO_COMPACT.load(Ordering::Relaxed))));
    def_s(gc, "auto_compact=", 1, |_, _, a, _| {
        AUTO_COMPACT.store(a[0].truthy(), Ordering::Relaxed);
        Ok(a[0])
    });
    def_s(gc, "compact", 0, compact);
    def_s(gc, "latest_compact_info", 0, |th, _, _, _| latest(th));
    def_s(gc, "verify_compaction_references", -1, verify);
}
