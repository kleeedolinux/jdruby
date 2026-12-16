#!/usr/bin/env bash
# obj1: build release, then size table (ours via alloc stats, CRuby via memsize_of).
#   bash bench/obj1_measure.sh [tag]
set -u
TAG="${1:-cur}"
cd "$(dirname "$0")/.."
cargo build --release -p jdruby 2>&1 | grep -E "^(error|warning: unused)" | head -20
B="$CARGO_TARGET_DIR/release/jdruby"
mkdir -p ~/jdruby/obj1-out
cp "$B" ~/jdruby/obj1-out/jdruby-$TAG
JDRUBY_ALLOC_STATS_TOP=200 JDRUBY_TIER=0 JDRUBY_ALLOC_STATS=1 timeout 300 "$B" bench/obj1_sizes.rb 2> ~/jdruby/obj1-out/sizes-$TAG.txt >/dev/null
grep "obj1_sizes.rb" ~/jdruby/obj1-out/sizes-$TAG.txt | sort -t: -k2 -n | head -80
echo "== CRuby"
timeout 120 ~/cmp1/ruby/bin/ruby bench/obj1_sizes.rb 2>&1 | head -40
