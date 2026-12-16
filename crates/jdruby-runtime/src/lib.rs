//! JDRuby runtime: object model, symbols, classes, dispatch, argument
//! binding, exceptions, procs, constants, variables and every `jd_rt_*`
//! entry point. Builtin classes live in `jdruby-core` and register their
//! methods through [`class::def`] and friends.
#![allow(clippy::missing_safety_doc, clippy::not_unsafe_ptr_arg_deref, static_mut_refs)]

pub mod args;
pub mod assume;
pub mod binding;
pub mod buf;
pub mod call;
pub mod class;
pub mod cpx;
pub mod entry;
pub mod exc;
#[cfg(unix)]
pub mod fiber;
#[cfg(unix)]
pub mod sched;
pub mod fx;
pub mod hash;
pub mod num;
pub mod obj;
pub mod sym;
pub mod vm;
pub mod vfs;

pub use jdruby_abi::*;
pub use args::*;
pub use binding::*;
pub use call::*;
pub use class::*;
pub use entry::*;
pub use exc::*;
#[cfg(unix)]
pub use fiber::*;
#[cfg(unix)]
pub use sched::*;
pub use hash::*;
pub use num::*;
pub use obj::*;
pub use sym::*;
pub use vm::*;
pub use num_bigint::BigInt;

/// Marker: a Ruby exception or non-local exit is pending on the thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exc;
/// Result of every fallible runtime operation.
pub type R<T = Value> = Result<T, Exc>;

/// Converts the compiled-code convention (UNDEF = pending) into `R`.
#[inline(always)]
pub fn chk(v: Value) -> R {
    if v.is_undef() { Err(Exc) } else { Ok(v) }
}
/// Converts `R` back into the compiled-code convention.
#[inline(always)]
pub fn unr(r: R) -> Value {
    match r {
        Ok(v) => v,
        Err(_) => Value::UNDEF,
    }
}

pub const PROC_ENV_OFFSET: usize = jdruby_abi::PROC_ENV_OFFSET;
pub const PROC_SELF_OFFSET: usize = jdruby_abi::PROC_SELF_OFFSET;

#[cfg(test)]
mod tests;
