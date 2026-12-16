#!/usr/bin/env bash
# rt23 (runs on the box, in the slot): restore the GC sources saved in
# ~/jdruby/rt23-orig (saved on the first run) and apply the patch files.
# usage: bash bench/gc/rt23_reapply.sh bench/gc/rt23_p1.py ...
set -euo pipefail
O=~/jdruby/rt23-orig
FILES="crates/jdruby-gc/src/collect.rs crates/jdruby-gc/src/lib.rs crates/jdruby-gc/src/heap.rs crates/jdruby-gc/src/tests.rs crates/jdruby-gc/src/thread.rs
 crates/jdruby-runtime/src/obj.rs crates/jdruby-runtime/src/class.rs crates/jdruby-runtime/src/entry.rs crates/jdruby-runtime/src/call.rs
 crates/jdruby-core/src/kernel.rs crates/jdruby-core/src/marshal.rs crates/jdruby-core/src/proc_.rs crates/jdruby-core/src/range.rs crates/jdruby-core/src/string.rs"
if [ ! -d "$O" ]; then
  mkdir -p "$O"
  for f in $FILES; do mkdir -p "$O/$(dirname $f)"; cp "$f" "$O/$f"; done
fi
for f in $FILES; do cp "$O/$f" "$f"; done
python3 bench/gc/rt23_apply.py . "$@"
