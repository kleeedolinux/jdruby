#!/usr/bin/env bash
# Temporary: wires jdruby-capi into the CLI inside a private box slot until
# the owners land the same change (requests: chat 22559 cg2, 22560 rt3).
# Idempotent. Never run on the shared tree.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
grep -q 'jdruby-capi' crates/jdruby/Cargo.toml || sed -i 's/^jdruby-core.workspace = true/jdruby-core.workspace = true\njdruby-capi.workspace = true/' crates/jdruby/Cargo.toml
if [ ! -f crates/jdruby/build.rs ]; then
  printf 'fn main() {\n    #[cfg(unix)]\n    println!("cargo:rustc-link-arg-bins=-rdynamic");\n}\n' > crates/jdruby/build.rs
fi
grep -q 'jdruby_capi::init' crates/jdruby/src/main.rs || sed -i 's/^\(\s*\)jdruby_runtime::set_loader(loader);/\1jdruby_runtime::set_loader(loader);\n\1jdruby_capi::init();/' crates/jdruby/src/main.rs
grep -q 'jdruby_capi::load_extension' crates/jdruby/src/main.rs || sed -i 's/^fn loader(th: &mut jdruby_runtime::Thread, path: &str) -> jdruby_runtime::R {/&\n    if path.ends_with(".so") {\n        return jdruby_capi::load_extension(th, path);\n    }/' crates/jdruby/src/main.rs
echo "slot patched"
