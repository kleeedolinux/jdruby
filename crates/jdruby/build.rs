// Export the C API (jdruby-capi rb_* symbols) from the executable so C
// extensions loaded with dlopen resolve it from the binary.
fn main() {
    if std::env::var("CARGO_CFG_UNIX").is_ok() {
        println!("cargo:rustc-link-arg-bins=-rdynamic");
    }
}
