//! The ABI contract shared by the compiler (`jdruby-codegen`), the runtime
//! (`jdruby-runtime`, `jdruby-core`), the collector (`jdruby-gc`) and native
//! extensions (`jdruby-capi`, `jdruby-native`).
//!
//! Nothing here allocates or has dependencies. Changing a layout or a
//! signature in this crate is an architecture change: it must be made in one
//! place (here) and every crate picks it up.
#![no_std]

pub mod frame;
pub mod meta;
pub mod object;
pub mod rtfns;
pub mod value;

pub use frame::*;
pub use meta::*;
pub use object::*;
pub use rtfns::*;
pub use value::*;
