#!/usr/bin/env bash
# cg32 (task 4, OPT-IN only): executable text laid out by a boot profile.
# 1. instrumented build (-Cprofile-generate, own target dir)
# 2. profile: `rails runner nil` warm (bench/cg32_boot.sh app), plus `-e 1`
# 3. every function with a non-zero entry count -> symbol ordering file
#    (hottest first; lld places them first, in that order)
# 4. release build linked with --symbol-ordering-file (own target dir)
#   bash bench/cg32_order.sh <outdir>      (run on the box from a slot root)
# Result: <outdir>/jdruby (ordered), <outdir>/boot.order
set -eu
O="$(realpath -m "${1:?outdir}")"; mkdir -p "$O"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
T="$(realpath -m "${CARGO_TARGET_DIR:-$ROOT/target}")"
PROF="$O/prof"; rm -rf "$PROF"; mkdir -p "$PROF"
PROFDATA="${LLVM_PROFDATA:-}"
if [ -z "$PROFDATA" ]; then
  for p in "$(rustc --print sysroot)"/lib/rustlib/*/bin/llvm-profdata ~/.rustup/toolchains/*/lib/rustlib/*/bin/llvm-profdata; do
    [ -x "$p" ] && { PROFDATA="$p"; break; }
  done
fi
PROFDATA="${PROFDATA:-llvm-profdata-18}"
echo "profdata: $PROFDATA"
cd "$ROOT"
echo "== instrumented build $(date +%T)"
# `--profile dist` (fat LTO) as tools/pgo.sh: an instrumented thin-LTO
# release build loses the llvm_dl.rs global_asm stubs (undefined LLVM*)
RUSTFLAGS="-Cprofile-generate=$PROF" CARGO_TARGET_DIR="$T-ordgen" cargo build -q --profile dist -p jdruby
G="$T-ordgen/dist/jdruby"
echo "== profile $(date +%T)"
A="$HOME/cg32b/app-ord"
[ -d "$A" ] || cp -r ~/perf1/apps/jd "$A"
BIN="$(mktemp -d)"; ln -sf "$G" "$BIN/jdruby"
(
  export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" PATH="$BIN:$PATH"
  export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0" LLVM_PROFILE_FILE="$PROF/boot-%p-%m.profraw"
  cd "$A/app"
  timeout 600 jdruby bin/rails runner nil > /dev/null 2>&1 || true   # warms the caches
  rm -f "$PROF"/*.profraw
  timeout 600 jdruby bin/rails runner nil > /dev/null 2>&1 || true
  timeout 60 jdruby -e 1 > /dev/null 2>&1 || true
)
rm -rf "$BIN"
"$PROFDATA" merge -o "$PROF/boot.profdata" "$PROF"/*.profraw
# "  Function count: N" follows each "  <name>:" line; local symbols are
# "<file>;<name>": keep the symbol part
"$PROFDATA" show --all-functions --counts "$PROF/boot.profdata" 2>/dev/null | awk '
  /^  [^ ].*:$/ { n = substr($0, 3, length($0) - 3); sub(/^.*;/, "", n); next }
  /Function count:/ { if (n != "" && $3 > 0) print $3, n; n = "" }' |
  sort -k1,1nr | awk '!s[$2]++ { print $2 }' > "$O/boot.order"
echo "ordered symbols: $(wc -l < "$O/boot.order")"
echo "== ordered build $(date +%T)"
RUSTFLAGS="-C link-arg=-Wl,--symbol-ordering-file=$O/boot.order -C link-arg=-Wl,--no-warn-symbol-ordering" \
  CARGO_TARGET_DIR="$T-ord" cargo build -q --release -p jdruby
cp "$T-ord/release/jdruby" "$O/jdruby"
readelf -p .comment "$O/jdruby" | grep -i -m1 lld || echo "WARNING: not linked by lld (ordering ignored)"
echo "== done $(date +%T)"
