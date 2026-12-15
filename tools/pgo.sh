#!/usr/bin/env bash
# Profile-guided build of the shipped binary (run on the box from the repo root):
#   bash tools/pgo.sh [out-binary]
# 1. build `--profile dist` instrumented (-Cprofile-generate)
# 2. train: bench/micro + bench/kernels in tiers 0 and 1, tests/lang (tier 0)
# 3. merge with llvm-profdata-18, rebuild `--profile dist` with -Cprofile-use
# Reproducible: the profile dir is wiped first; training inputs are in-tree.
set -eu
OUT="${1:-$CARGO_TARGET_DIR/dist/jdruby-pgo}"
T="$(realpath -m "${CARGO_TARGET_DIR:-target}")"
PROF="$T/pgo-data"
# The raw profile format follows rustc's LLVM (23 here), not the system
# LLVM 18 the JIT links against: use the toolchain's llvm-profdata
# (llvm-tools component), else any installed toolchain's, else -18.
PROFDATA="${LLVM_PROFDATA:-}"
if [ -z "$PROFDATA" ]; then
  for p in "$(rustc --print sysroot)"/lib/rustlib/*/bin/llvm-profdata ~/.rustup/toolchains/*/lib/rustlib/*/bin/llvm-profdata; do
    [ -x "$p" ] && { PROFDATA="$p"; break; }
  done
fi
PROFDATA="${PROFDATA:-llvm-profdata-18}"
echo "profdata: $PROFDATA"
rm -rf "$PROF"; mkdir -p "$PROF"
echo "== instrumented build"
RUSTFLAGS="-Cprofile-generate=$PROF" CARGO_TARGET_DIR="$T/pgo-gen" \
  cargo build -q --profile dist -j12 -p jdruby
J="$T/pgo-gen/dist/jdruby"
echo "== training"
for f in bench/micro/*.rb bench/kernels/*.rb; do
  for t in 0 1; do JDRUBY_TIER=$t timeout 300 "$J" "$f" >/dev/null 2>&1 || echo "train fail $f tier $t"; done
done
for f in tests/lang/*/*.rb; do
  (cd "$(dirname "$f")" && JDRUBY_TIER=0 timeout 60 "$OLDPWD/$J" "$(basename "$f")" >/dev/null 2>&1) || true
done
"$PROFDATA" merge -o "$PROF/merged.profdata" "$PROF"/*.profraw
echo "== optimised build"
RUSTFLAGS="-Cprofile-use=$PROF/merged.profdata -Cllvm-args=-pgo-warn-missing-function=false" \
  CARGO_TARGET_DIR="$T/pgo-use" cargo build -q --profile dist -j12 -p jdruby
mkdir -p "$(dirname "$OUT")"
cp "$T/pgo-use/dist/jdruby" "$OUT"
echo "pgo binary: $OUT"
