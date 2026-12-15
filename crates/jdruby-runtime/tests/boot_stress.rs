//! Regression: booting the runtime under JDRUBY_GC_STRESS. The VM root
//! provider used to be registered only after bootstrap, so collections during
//! bootstrap freed the core classes / main object (later SIGSEGV in
//! find_method after eval/require). Own test binary: init reads the env once.
use jdruby_runtime::class::*;
use jdruby_runtime::vm::*;

#[test]
fn boot_under_gc_stress_keeps_core_classes() {
    std::env::set_var("JDRUBY_GC_STRESS", "1");
    let _th = init(vec![]);
    // debug builds assert "precise visit of non-object" on a freed root
    jdruby_gc::collect(true);
    let k = define_class("BootStressK", vm().c.object);
    for _ in 0..1000 {
        let _ = jdruby_runtime::obj::new_object(k);
    }
    jdruby_gc::collect(true);
    assert_eq!(class_name(vm().c.object), "Object");
    assert_eq!(class_name(k), "BootStressK");
    assert_eq!(ancestors(k)[1], vm().c.object);
}
