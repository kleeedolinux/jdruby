//! The `jdruby` command: `ruby`-compatible where the options overlap. The
//! driver lives in the library (`driver.rs`) so ahead-of-time executables
//! (`jdruby build`) share it.

fn main() {
    jdruby_aot::driver::main()
}
