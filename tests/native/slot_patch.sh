#!/usr/bin/env bash
# Applied ONLY inside the nat box slot (never to the repo) until cg/rt2 land
# the requested one-liners: CLI calls jdruby_native::init, Kind::Data typed.
set -e
M=crates/jdruby/src/main.rs
if ! grep -q jdruby_native crates/jdruby/Cargo.toml; then
  sed -i 's/^jdruby-core.workspace = true/jdruby-core.workspace = true\njdruby-native.workspace = true/' crates/jdruby/Cargo.toml
fi
if ! grep -q "jdruby_native::init" $M; then
  sed -i 's/^\(\s*\)JIT.with(|j| \*j.borrow_mut() = Some(make_jit(o.opt, false)));/&\n\1jdruby_native::init(\&jdruby_native::Options::default());/' $M
fi
O=crates/jdruby-runtime/src/obj.rs
if ! grep -q "Kind::Data as u8" $O; then
  sed -i 's/            || k == Kind::Set as u8 => {}/            || k == Kind::Set as u8\n            || k == Kind::Data as u8 => {}/' $O
  sed -i 's/^        Kind::Set,$/        Kind::Set,\n        Kind::Data,/' $O
fi
