//! Start-up glue linked into ahead-of-time executables (`jdruby build`).
//! The emitted object's `main` calls `jdruby_aot_start`.

pub mod driver;
mod premain;
mod prof;

use jdruby_abi::{FuncMeta, JdFn};
use std::ffi::{c_char, CStr};

/// mimalloc for every Rust allocation of the CLI and of AOT executables
/// (both link this library).
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// # Safety
/// Called once from the generated C `main` with the process arguments, the
/// module init function and the entry function of the compiled script.
#[no_mangle]
pub unsafe extern "C" fn jdruby_aot_start(
    argc: i32,
    argv: *const *const c_char,
    init: unsafe extern "C" fn() -> *const FuncMeta,
    entry: JdFn,
) -> i32 {
    let mut args = Vec::new();
    for i in 1..argc.max(0) as usize {
        args.push(CStr::from_ptr(*argv.add(i)).to_string_lossy().into_owned());
    }
    let prog = if argc > 0 { CStr::from_ptr(*argv).to_string_lossy().into_owned() } else { "jdruby".into() };
    driver::aot_main(prog, args, init, entry)
}

/// Initialises the runtime and the core library (shared by the JIT driver
/// and AOT executables).
/// `args` are ARGV; `program` is `$0`.
pub fn boot(program: &str, args: Vec<String>) {
    jdruby_core::init(args);
    jdruby_core::set_program_name(program);
}

/// Implementation of the `jd_rt_core_classes` runtime entry (see
/// jdruby-abi rtfns.rs): table of core classes, filled on first call (after
/// boot). Classes are never freed or moved.
#[no_mangle]
pub extern "C" fn jd_rt_core_classes(_th: *mut u8) -> *const u64 {
    use std::sync::OnceLock;
    static T: OnceLock<[u64; jdruby_abi::CORE_CLASS_COUNT]> = OnceLock::new();
    T.get_or_init(|| {
        let c = &jdruby_runtime::vm().c;
        [c.integer.0, c.float.0, c.nil.0, c.true_.0, c.false_.0, c.symbol.0, c.array.0, c.hash.0, c.string.0]
    })
    .as_ptr()
}

/// `jd_rt_inline_check` (jdruby-abi rtfns.rs `DRIVER_FNS`): guard of an
/// inlined call site.
#[no_mangle]
pub extern "C" fn jd_rt_inline_check(_th: *mut u8, recv: u64, name: u64, key: u64, kind: u64, cache: *mut u64) -> u64 {
    use jdruby_runtime::{class_of, find_method, rme, vm, MeKind, Value, Visi};
    // 0x200: `recv` is already the class (scalar-replaced fresh object)
    let cls = if kind & 0x200 != 0 { Value(recv) } else { class_of(Value(recv)) };
    let fcall = kind & 0x100 != 0;
    let ok = match find_method(cls, Value(name)) {
        Some(me) => {
            let m = rme(me);
            let visible = match m.visi {
                Visi::Public => true,
                Visi::Private => fcall,
                Visi::Protected => false,
            };
            let same = match kind & 0xff {
                0 => m.kind == MeKind::Compiled && m.meta() as u64 == key,
                2 => m.kind == MeKind::AttrReader && m.extra.0 == key,
                3 => m.kind == MeKind::AttrWriter && m.extra.0 == key,
                _ => false,
            };
            if visible && same { me.0 } else { Value::FALSE.0 }
        }
        None => Value::FALSE.0,
    };
    unsafe {
        *cache = cls.0;
        *cache.add(1) = vm().method_serial;
        *cache.add(2) = ok;
    }
    ok
}

/// `jd_rt_new_check` (jdruby-abi rtfns.rs `DRIVER_FNS`): guard of an inlined
/// `cls.new`.
#[no_mangle]
pub extern "C" fn jd_rt_new_check(_th: *mut u8, cls: u64, init: *const FuncMeta, cache: *mut u64) -> u64 {
    use jdruby_runtime::{alloc_object, cdata, class_of, find_method, is_class, rme, sym, vm, AllocFn, MeKind, Value};
    let c = Value(cls);
    let ok = (|| {
        if !c.is_heap() || !is_class(c) || cdata(c).singleton || cdata(c).alloc != Some(alloc_object as AllocFn) {
            return None;
        }
        let new = find_method(class_of(c), sym::NEW)?;
        let base = find_method(class_of(vm().c.object), sym::NEW)?;
        if new != base || rme(new).kind != MeKind::Builtin {
            return None;
        }
        let me = find_method(c, sym::INITIALIZE)?;
        (rme(me).kind == MeKind::Compiled && rme(me).meta() == init).then_some(me.0)
    })()
    .unwrap_or(Value::FALSE.0);
    unsafe {
        *cache = cls;
        *cache.add(1) = vm().method_serial;
        *cache.add(2) = ok;
    }
    ok
}

/// `jd_rt_obj_new` (jdruby-abi rtfns.rs `DRIVER_FNS`).
#[no_mangle]
pub extern "C" fn jd_rt_obj_new(_th: *mut u8, cls: u64) -> u64 {
    jdruby_runtime::new_object(jdruby_runtime::Value(cls)).0
}

/// Implementation of the `jd_rt_const_serial` runtime entry (see
/// jdruby-abi rtfns.rs). The VM lives at a fixed address after boot.
#[no_mangle]
pub extern "C" fn jd_rt_const_serial(_th: *mut u8) -> *const u64 {
    &jdruby_runtime::vm().const_serial as *const u64
}
