//! CRuby C API (ruby.h) for native gems.
//!
//! Every `#[no_mangle] extern "C"` function here is part of the API the
//! headers in `include/` declare. The jdruby executable exports them
//! dynamically (`-rdynamic`), so a C extension built with
//! `tools/build_ext.sh` resolves them when [`load_extension`] dlopens it.
//!
//! Representation: `VALUE` is our [`Value`] (bit-identical tagging to
//! CRuby). `ID` is the bits of the (always static) Symbol, so
//! `ID2SYM`/`SYM2ID` are the identity. Object internals are reached only
//! through functions (`rb_jd_*`), never through C struct layouts.
//! Non-local exits: see [`jmp`].
#![allow(non_upper_case_globals, non_snake_case, static_mut_refs, clippy::missing_safety_doc)]

pub mod jmp;
pub mod method;
pub mod data;
pub mod string;
pub mod array;
pub mod hash;
pub mod st;
pub mod num;
pub mod object;
pub mod misc;
pub mod regex;
pub mod debug;

use jdruby_runtime::*;
use std::ffi::{c_char, c_int, c_void, CStr};

pub type VALUE = Value;
pub type ID = u64;

#[inline(always)]
pub fn th() -> &'static mut Thread {
    main_thread()
}
#[inline]
pub unsafe fn cbytes<'a>(p: *const c_char) -> &'a [u8] {
    if p.is_null() { &[] } else { CStr::from_ptr(p).to_bytes() }
}
#[inline]
pub unsafe fn cstr<'a>(p: *const c_char) -> &'a str {
    std::str::from_utf8_unchecked(cbytes(p))
}
#[inline]
pub unsafe fn mem<'a>(p: *const c_char, n: i64) -> &'a [u8] {
    if p.is_null() || n <= 0 { &[] } else { std::slice::from_raw_parts(p as *const u8, n as usize) }
}
#[inline]
pub unsafe fn vals<'a>(p: *const Value, n: c_int) -> &'a [Value] {
    if p.is_null() || n <= 0 { &[] } else { std::slice::from_raw_parts(p, n as usize) }
}
/// ID -> Symbol. Our IDs are the Symbol bits; CRuby also lets extensions
/// pass single-character operator IDs as their char code (`'+'`).
#[inline(always)]
pub fn id2sym(id: ID) -> Value {
    if id < 0x100 && id & 0xff != 0x0c {
        return op_sym(id);
    }
    Value(id)
}
#[cold]
fn op_sym(id: ID) -> Value {
    intern_bytes(&[id as u8])
}
#[inline(always)]
pub fn sym2id(v: Value) -> ID {
    v.0
}
/// Symbol or String -> Symbol value (`rb_to_id`).
pub fn to_sym(v: Value) -> Value {
    if v.is_static_sym() { v } else { ok(expect_sym(th(), v)) }
}
pub use jmp::ok;

macro_rules! globals {
    ($($g:ident = $f:ident),* $(,)?) => {
        $(#[no_mangle] pub static mut $g: Value = Value::NIL;)*
        fn init_globals() {
            let c = &vm().c;
            unsafe { $($g = c.$f;)* }
        }
    };
}
globals! {
    rb_mKernel = kernel, rb_mComparable = comparable, rb_mEnumerable = enumerable, rb_mMath = math,
    rb_mGC = gc, rb_mProcess = process, rb_mErrno = errno, rb_mMarshal = marshal,
    rb_cBasicObject = basic_object, rb_cObject = object, rb_cModule = module, rb_cClass = class,
    rb_cNilClass = nil, rb_cTrueClass = true_, rb_cFalseClass = false_, rb_cNumeric = numeric,
    rb_cInteger = integer, rb_cFloat = float, rb_cRational = rational, rb_cComplex = complex,
    rb_cString = string, rb_cSymbol = symbol, rb_cArray = array, rb_cHash = hash, rb_cRange = range,
    rb_cProc = proc_, rb_cMethod = method, rb_cUnboundMethod = unbound_method, rb_cStruct = struct_,
    rb_cRegexp = regexp, rb_cMatch = match_data, rb_cTime = time, rb_cIO = io, rb_cFile = file,
    rb_cDir = dir, rb_cEnumerator = enumerator, rb_cEncoding = encoding, rb_cBinding = binding,
    rb_cThread = thread, rb_cRandom = random, rb_cSet = set,
    rb_eException = exception, rb_eNoMemError = no_memory_error, rb_eScriptError = script_error,
    rb_eLoadError = load_error, rb_eNotImpError = not_implemented_error, rb_eSyntaxError = syntax_error,
    rb_eSecurityError = security_error, rb_eSignal = signal_exception, rb_eInterrupt = interrupt,
    rb_eSystemExit = system_exit, rb_eSysStackError = system_stack_error, rb_eStandardError = standard_error,
    rb_eArgError = argument_error, rb_eEncodingError = encoding_error, rb_eFiberError = fiber_error,
    rb_eIOError = io_error, rb_eEOFError = eof_error, rb_eIndexError = index_error, rb_eKeyError = key_error,
    rb_eStopIteration = stop_iteration, rb_eLocalJumpError = local_jump_error, rb_eNameError = name_error,
    rb_eNoMethodError = no_method_error, rb_eRangeError = range_error, rb_eFloatDomainError = float_domain_error,
    rb_eRegexpError = regexp_error, rb_eRuntimeError = runtime_error, rb_eFrozenError = frozen_error,
    rb_eSystemCallError = system_call_error, rb_eThreadError = thread_error, rb_eTypeError = type_error,
    rb_eZeroDivError = zero_division_error, rb_eNoMatchingPatternError = no_matching_pattern_error,
    rb_eNoMatchingPatternKeyError = no_matching_pattern_key_error,
}
/// Globals resolved by constant path (nil if the core does not define them).
#[no_mangle] pub static mut rb_eEncCompatError: Value = Value::NIL;
#[no_mangle] pub static mut rb_eMathDomainError: Value = Value::NIL;
#[no_mangle] pub static mut rb_eFatal: Value = Value::NIL;
#[no_mangle] pub static mut rb_cStat: Value = Value::NIL;
#[no_mangle] pub static mut rb_mFileTest: Value = Value::NIL;
#[no_mangle] pub static mut rb_mWaitReadable: Value = Value::NIL;
#[no_mangle] pub static mut rb_mWaitWritable: Value = Value::NIL;
#[no_mangle] pub static mut rb_eIOTimeoutError: Value = Value::NIL;
#[no_mangle] pub static mut rb_cData: Value = Value::NIL;
#[no_mangle] pub static mut rb_stdin: Value = Value::NIL;
#[no_mangle] pub static mut rb_stdout: Value = Value::NIL;
#[no_mangle] pub static mut rb_stderr: Value = Value::NIL;
#[no_mangle] pub static mut rb_fs: Value = Value::NIL;
#[no_mangle] pub static mut rb_output_fs: Value = Value::NIL;
#[no_mangle] pub static mut rb_rs: Value = Value::NIL;
#[no_mangle] pub static mut rb_default_rs: Value = Value::NIL;
#[no_mangle] pub static mut rb_output_rs: Value = Value::NIL;
#[no_mangle] pub static mut rb_argv0: Value = Value::NIL;

pub fn path_lookup(path: &str) -> Option<Value> {
    let mut c = vm().c.object;
    for part in path.split("::") {
        c = const_lookup(c, intern(part))?;
    }
    Some(c)
}

static mut INITED: bool = false;

/// Boot hook: fills the `rb_c*`/`rb_e*` globals and registers GC roots.
/// Idempotent; called by the CLI after the runtime booted.
pub fn init() {
    unsafe {
        if INITED {
            return;
        }
        INITED = true;
    }
    // Install the optional native I/O wakeup before loading any extensions.
    misc::init_io_interrupt();
    init_globals();
    unsafe {
        rb_eEncCompatError = path_lookup("Encoding::CompatibilityError").unwrap_or(vm().c.encoding_error);
        rb_eMathDomainError = path_lookup("Math::DomainError").unwrap_or(vm().c.argument_error);
        rb_eFatal = path_lookup("fatal").unwrap_or(vm().c.exception);
        rb_cStat = path_lookup("File::Stat").unwrap_or(Value::NIL);
        rb_mFileTest = path_lookup("FileTest").unwrap_or(Value::NIL);
        rb_mWaitReadable = path_lookup("IO::WaitReadable").unwrap_or(Value::NIL);
        rb_mWaitWritable = path_lookup("IO::WaitWritable").unwrap_or(Value::NIL);
        rb_eIOTimeoutError = path_lookup("IO::TimeoutError").unwrap_or(vm().c.io_error);
        rb_cData = vm().c.object;
        // The C globals belong to the main Ractor even when a different
        // Ractor is the first to load a native extension.
        let stdio = |name: &str| vm().globals.get(&intern(name).0).map_or(Value::NIL, |g| g.val);
        rb_stdin = stdio("$stdin");
        rb_stdout = stdio("$stdout");
        rb_stderr = stdio("$stderr");
        data::rb_gc_register_address(&raw mut rb_stdin);
        data::rb_gc_register_address(&raw mut rb_stdout);
        data::rb_gc_register_address(&raw mut rb_stderr);
        vm().hooks.set_stdio = Some(|index, v| match index {
            0 => rb_stdin = v,
            1 => rb_stdout = v,
            2 => rb_stderr = v,
            _ => unreachable!(),
        });
        rb_default_rs = str_from("\n");
        freeze(rb_default_rs);
        rb_rs = rb_default_rs;
        rb_fs = Value::NIL;
        rb_output_fs = Value::NIL;
        rb_output_rs = Value::NIL;
        rb_argv0 = gvar_raw("$0");
        add_root(rb_default_rs);
    }
    data::init_gc();
    string::init_enc();
    // ObjectSpace.__jd_dsize(obj): dsize of a C-extension typed data object, or nil
    // (lib/objspace.rb memsize_of; msgpack Buffer/Factory memsize specs). compat5
    if let Some(os) = path_lookup("ObjectSpace") {
        unsafe { method::rb_define_singleton_method(os, c"__jd_dsize".as_ptr(), jd_dsize as *const std::ffi::c_void, 1) };
        unsafe { method::rb_define_singleton_method(os, c"__jd_struct_name".as_ptr(), jd_struct_name as *const std::ffi::c_void, 1) };
    }
}
/// ObjectSpace.__jd_struct_name(obj): wrap_struct_name of a typed data object, or nil
/// (ObjectSpace.dump "struct": sqlite3 test_typed_data_struct_name). compat5
unsafe extern "C" fn jd_struct_name(_s: Value, o: Value) -> Value {
    let Some(d) = data::cdata_of(o) else { return Value::NIL };
    if d.ty.is_null() || (*d.ty).wrap_struct_name.is_null() {
        return Value::NIL;
    }
    str_from(CStr::from_ptr((*d.ty).wrap_struct_name).to_string_lossy().as_ref())
}
unsafe extern "C" fn jd_dsize(_s: Value, o: Value) -> Value {
    let Some(d) = data::cdata_of(o) else { return Value::NIL };
    if d.ty.is_null() || d.data.is_null() {
        return Value::fixnum(0);
    }
    match (*d.ty).function.dsize {
        Some(f) => Value::fixnum(f(d.data) as i64),
        None => Value::fixnum(0),
    }
}

extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(h: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;
/// An extension's own definitions win over same-named symbols already in the process.
/// jdruby links libLLVM, which pulls the system libxml2 in; nokogiri links its vendored
/// libxml2 statically and must call that one, not the system copy (CRuby's process has no
/// libxml2, so plain RTLD_GLOBAL is enough there). rb_* still resolve from the binary.
const RTLD_DEEPBIND: c_int = 0x8;

/// `require` of a `.so`: dlopen + `Init_<basename>()`.
pub fn load_extension(th: &mut Thread, path: &str) -> R {
    init();
    let base = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let cpath = std::ffi::CString::new(path).unwrap();
    let h = unsafe { dlopen(cpath.as_ptr(), RTLD_NOW | RTLD_GLOBAL | RTLD_DEEPBIND) };
    if h.is_null() {
        let e = unsafe { cstr(dlerror()).to_string() };
        return Err(th.raise(vm().c.load_error, format!("{e} - {path}")));
    }
    let sym = std::ffi::CString::new(format!("Init_{base}")).unwrap();
    let f = unsafe { dlsym(h, sym.as_ptr()) };
    if f.is_null() {
        return Err(th.raise(vm().c.load_error, format!("{path}: undefined symbol Init_{base}")));
    }
    let f: unsafe extern "C" fn() = unsafe { std::mem::transmute(f) };
    jmp::catch(|| {
        unsafe { f() };
        Value::TRUE
    })
}
