//! Core classes and builtins of JDRuby. Each class lives in its own module and
//! registers its methods through `jdruby_runtime::{def, def_s, def_private, def_mf}`.
#![allow(clippy::type_complexity, clippy::missing_safety_doc)]

#[macro_use]
pub mod util;
pub mod zlib;
pub mod array;
pub mod cgi;
pub mod complex;
pub mod conc;
pub mod digest;
pub mod enumerable;
pub mod enumerator;
pub mod exception;
pub mod format;
pub mod hash;
pub mod io;
pub mod kernel;
pub mod marshal;
pub mod misc;
pub mod process;
pub mod psych;
pub mod socket;
pub mod sys;
pub mod time;
pub mod weakmap;
pub mod tls;
pub mod module;
pub mod numeric;
mod objspace;
pub mod openssl;
pub mod pack;
pub mod proc_;
pub mod r2k;
pub mod random;
pub mod range;
pub mod regexp;
pub mod string;
pub mod strscan;
pub mod stringio;
pub mod struct_;

pub use jdruby_runtime;
use jdruby_runtime::*;

/// Full initialization: runtime bootstrap plus every builtin class. `args`
/// are the script arguments (ARGV); `args[0]` of the VM is `$0` when set via
/// `set_program_name`. Idempotent.
pub fn init(args: Vec<String>) -> &'static mut Thread {
    let fresh = !vm_ready();
    let th = jdruby_runtime::init(args.clone());
    if !fresh {
        return th;
    }
    kernel::init();
    module::init();
    exception::init();
    numeric::init();
    complex::init();
    string::init();
    regexp::init();
    array::init();
    hash::init();
    range::init();
    enumerable::init();
    enumerator::init();
    proc_::init();
    struct_::init();
    io::init();
    stringio::init();
    misc::init(&args);
    objspace::init();
    time::init();
    process::init();
    strscan::init();
    zlib::init();
    socket::init();
    cgi::init();
    digest::init();
    psych::init();
    openssl::init();
    random::init();
    conc::init();
    kernel::init_location();
    marshal::init();
    r2k::init();
    finish_boot();
    th
}
/// The initial script name is also Process.argv0. Only a later assignment
/// from Ruby changes the operating system title.
pub fn set_program_name(name: &str) {
    let prog = freeze(str_from(name));
    ivar_set_raw(vm().c.process, intern("__argv0"), prog);
    if let Some(var) = vm().globals.get_mut(&intern("$0").0) {
        var.val = prog;
    }
}

#[cfg(test)]
mod tests;
