#!/usr/bin/env bash
# cg30: gate parts that need cargo / the rails app (run from the slot).
#   bash bench/cg30_gate2.sh <out>
O="${1:?out}"
cd "$(dirname "$0")/.." || exit 1
export CARGO_BUILD_JOBS=8
cargo build --release > "$O.build" 2>&1 || { echo "build failed" > "$O"; exit 1; }
B="$CARGO_TARGET_DIR/release/jdruby"
D="${O%.txt}_bin"; mkdir -p "$D" && cp "$B" "$D/jdruby"
{
echo "== binary $(md5sum "$B" | cut -c1-8)"
echo "cli: $(cargo test --release -p jdruby 2>&1 | grep -E "^test result|FAILED|panicked" | tr '\n' ' ')"
echo "lower/ir: $(cargo test --release -p jdruby-lower -p jdruby-ir -p jdruby-opt 2>&1 | grep -E "^test result|FAILED" | tr '\n' ' ')"
for m in cold warm; do echo "rails_app $m: $(JD="$D/jdruby" W="$HOME/cg30b/railsapp" PORT=28320 bash tools/gem_rails_app.sh 2>&1 | grep -E "fails:|rror" | tail -3 | tr '\n' ' ')"; done
} > "$O" 2>&1
echo done >> "$O"
