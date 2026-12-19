// Export the C API (jdruby-capi rb_* symbols) from the executable so C
// extensions loaded with dlopen resolve it from the binary.
fn main() {
    if std::env::var("CARGO_CFG_UNIX").is_ok() {
        println!("cargo:rustc-link-arg-bins=-rdynamic");
    }
    println!("cargo:rerun-if-changed=etc.c");
    println!("cargo:rerun-if-changed=../../include");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
    {
        build_etc();
    }
}

// Keep native stdlib files next to the executable. Resolve that directory
// at runtime so relocating an installation never consults a build host.
fn build_etc() {
    use std::{env, fs, path::PathBuf};
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // Cargo supports both build/<crate>-<hash>/out and build/<crate>/<hash>/out.
    let dir = out.ancestors().find(|d| d.ends_with("build"))
        .and_then(|d| d.parent()).expect("Cargo profile directory").join("jdruby-ext");
    let tmp = out.join("etc.so");
    let mut cc = cc::Build::new().get_compiler().to_command();
    let status = cc.args(["-fPIC", "-shared", "-Wl,-z,relro,-z,now", "-I../../include", "etc.c", "-o"])
        .arg(&tmp).status().expect("compile etc.so");
    assert!(status.success(), "compiling etc.so failed");
    fs::create_dir_all(&dir).expect("create extension directory");
    // Replace the file in one step, even if the previous build is loaded.
    fs::rename(tmp, dir.join("etc.so")).expect("install etc.so");
}
