#!/usr/bin/env bash
# obj2: build release (normal) + a heap-profiling variant (System allocator, line tables)
# into ~/jdruby/obj2-out/{jdruby-base,jdruby-sys}. Run from the slot root.
set -e
OUT=$HOME/jdruby/cg26-out; mkdir -p $OUT/base $OUT/sys
[ "${BASE:-1}" = 1 ] && cargo build --release -p jdruby 2>&1 | tail -3
[ "${BASE:-1}" = 1 ] && cp $CARGO_TARGET_DIR/release/jdruby $OUT/base/jdruby
if [ "${SYS:-1}" = 1 ]; then
  sed -i 's/static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;/static GLOBAL: std::alloc::System = std::alloc::System;/' crates/jdruby/src/aot.rs
  echo 'extern crate mimalloc as _cg26_keep;' >> crates/jdruby/src/aot.rs
  CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_TARGET_DIR=$CARGO_TARGET_DIR-sys cargo build --release -p jdruby 2>&1 | tail -3
  cp $CARGO_TARGET_DIR-sys/release/jdruby $OUT/sys/jdruby
  git checkout crates/jdruby/src/aot.rs 2>/dev/null || sed -i 's/static GLOBAL: std::alloc::System = std::alloc::System;/static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;/' crates/jdruby/src/aot.rs
  sed -i '/_cg26_keep/d' crates/jdruby/src/aot.rs
fi
ls -la $OUT/*/jdruby
which heaptrack heaptrack_print || true
