//! mimalloc options set before the first allocation (mem1).
//!
//! `tune_malloc` in `driver::main` runs after Rust's runtime start-up has
//! already allocated, i.e. after mimalloc initialised its first arena with
//! the default `arena_eager_commit`; setting option 4 then has no effect on
//! that arena. Measured (fib.rb, release, best of 5): peak RSS 22.1 MB with
//! the late setter vs 12.3 MB with `MIMALLOC_ARENA_EAGER_COMMIT=0` in the
//! environment, same time. This constructor runs from `.init_array` with a
//! high priority, before std's start-up and mimalloc's own constructor.
//! Environment variables still win (they are not overridden here).

use std::ffi::{c_char, c_long};

extern "C" {
    fn mi_option_set(option: i32, value: c_long);
    fn getenv(name: *const c_char) -> *const c_char;
}

extern "C" fn premain() {
    unsafe {
        if getenv(c"MIMALLOC_ARENA_EAGER_COMMIT".as_ptr()).is_null() {
            mi_option_set(4, 0);
        }
        if getenv(c"MIMALLOC_PURGE_DELAY".as_ptr()).is_null() {
            mi_option_set(15, 1);
        }
    }
}

#[used]
#[link_section = ".init_array.00101"]
static PREMAIN: extern "C" fn() = premain;

/// Referenced from `driver::main` so the linker keeps this object (and its
/// constructor) in every binary, AOT executables included.
#[inline(never)]
pub fn keep() -> usize {
    PREMAIN as usize
}
