#!/usr/bin/env bash
# obj1: in this box slot only: set jdruby_abi::OBJ_BASE_SIZE to $1 (16 or 24).
cd "$(dirname "$0")/.."
sed -i "s/^pub const OBJ_BASE_SIZE: usize = [0-9]*;/pub const OBJ_BASE_SIZE: usize = $1;/" crates/jdruby-abi/src/meta.rs
grep -n "^pub const OBJ_BASE_SIZE" crates/jdruby-abi/src/meta.rs
