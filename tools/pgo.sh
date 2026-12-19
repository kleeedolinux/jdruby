#!/usr/bin/env bash
# Profile-guided build of the shipped binary (run on the box from the repo root):
#   bash tools/pgo.sh [out-binary [training-command [args ...]]]
# 1. build `--profile dist` instrumented (-Cprofile-generate)
# 2. train: micro + kernels in tiers 0/1 and language tests in tier 0,
#    or a representative workload that runs the instrumented binary ($JD).
# 3. merge with rustc's llvm-profdata and rebuild with -Cprofile-use
set -euo pipefail
T="$(realpath -m "${CARGO_TARGET_DIR:-target}")"
OUT="${1:-$T/dist/jdruby-pgo}"
if (( $# )); then shift; fi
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
echo "== instrumented build"
# Profiling retains otherwise unused inkwell functions whose symbols are
# outside our lazy-loader stubs. Link LLVM only in the training executable.
RUSTFLAGS="-Cprofile-generate=$PROF" CARGO_TARGET_DIR="$T/pgo-gen" \
  cargo rustc -q --profile dist -j12 -p jdruby --bin jdruby -- \
    "-Clink-arg=-L${LLVM_SYS_181_PREFIX:-/usr/lib/llvm-18}/lib" -Clink-arg=-lLLVM-18
J="$T/pgo-gen/dist/jdruby"
echo "== training"
mkdir -p "$PROF"
# Start after cargo's build scripts. Never merge counters from an earlier run.
raw=$(mktemp -d "$PROF/train.XXXXXXXX")
(
  export LLVM_PROFILE_FILE="$raw/%m.profraw"
  if (( $# )); then
    export JD="$J"
    "$@"
  else
    for f in bench/micro/*.rb bench/kernels/*.rb; do
      for t in 0 1; do JDRUBY_TIER=$t timeout 300 "$J" "$f" >/dev/null; done
    done
    # Some language fixtures intentionally raise or exit nonzero.
    shopt -s globstar nullglob
    for f in tests/lang/**/*.rb; do
      [[ ${f##*/} == _* ]] && continue
      (cd "$(dirname "$f")" && JDRUBY_TIER=0 timeout 60 "$J" "${f##*/}" >/dev/null 2>&1) ||
        { rc=$?; if (( rc >= 124 )); then echo "training failed ($rc): $f" >&2; exit "$rc"; fi; }
    done
  fi
)
"$PROFDATA" merge -o "$raw/merged.profdata" "$raw"/*.profraw
echo "== optimised build"
# Cargo keys on the flag, not the contents of an overwritten profile.
RUSTFLAGS="-Cprofile-use=$raw/merged.profdata -Cllvm-args=-pgo-warn-missing-function=false" \
  CARGO_TARGET_DIR="$T/pgo-use" cargo build -q --profile dist -j12 -p jdruby
mkdir -p "$(dirname "$OUT")"
cp "$T/pgo-use/dist/jdruby" "$OUT"
if [[ -f "$T/pgo-use/dist/jdruby-ext/etc.so" ]]; then
  mkdir -p "$(dirname "$OUT")/jdruby-ext"
  cp "$T/pgo-use/dist/jdruby-ext/etc.so" "$(dirname "$OUT")/jdruby-ext/"
fi
echo "pgo binary: $OUT"
