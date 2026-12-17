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
# REUSE_PROFILE=1: skip the instrumented build + profile (reuse <outdir>/prof)
PROF="$O/prof"; [ -n "${REUSE_PROFILE:-}" ] || { rm -rf "$PROF"; mkdir -p "$PROF"; }
PROFDATA="${LLVM_PROFDATA:-}"
if [ -z "$PROFDATA" ]; then
  for p in "$(rustc --print sysroot)"/lib/rustlib/*/bin/llvm-profdata ~/.rustup/toolchains/*/lib/rustlib/*/bin/llvm-profdata; do
    [ -x "$p" ] && { PROFDATA="$p"; break; }
  done
fi
PROFDATA="${PROFDATA:-llvm-profdata-18}"
echo "profdata: $PROFDATA"
cd "$ROOT"
if [ -z "${REUSE_PROFILE:-}" ]; then
echo "== instrumented build $(date +%T)"
# The same `release` profile as the ordered build (symbol names carry the
# crate hashes of the profile). The counters keep inkwell functions alive
# whose LLVM symbols llvm_dl.rs has no stub for: trap stubs for them,
# generated from the failed link, linked into this profiling binary only.
: > "$O/llvmstubs.c"
GENF="-Cprofile-generate=$PROF -C link-arg=-Wl,--error-limit=0 -C link-arg=$O/llvmstubs.o"
for try in 1 2 3; do
  cc -c -fPIC -o "$O/llvmstubs.o" "$O/llvmstubs.c"
  touch crates/jdruby/src/main.rs
  if RUSTFLAGS="$GENF" CARGO_TARGET_DIR="$T-ordgen" cargo build -q --release -p jdruby > "$O/gen.log" 2>&1; then break; fi
  grep -oE "undefined symbol: LLVM[A-Za-z0-9_]+" "$O/gen.log" | awk '{print $3}' | sort -u | awk '{print "void " $1 "(void) { __builtin_trap(); }"}' >> "$O/llvmstubs.c"
  sort -u -o "$O/llvmstubs.c" "$O/llvmstubs.c"
  echo "try $try: $(wc -l < "$O/llvmstubs.c") LLVM stubs"
  [ "$try" = 3 ] && { tail -20 "$O/gen.log"; exit 1; }
done
G="$T-ordgen/release/jdruby"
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
fi
"$PROFDATA" merge -o "$PROF/boot.profdata" "$PROF"/*.profraw
# "    Block counts: [entry, ...]" follows each "  <name>:" line; local
# symbols are "<cgu>;<name>": keep the symbol part
"$PROFDATA" show --all-functions --counts "$PROF/boot.profdata" 2>/dev/null | awk '
  /^  [^ ].*:$/ { n = substr($0, 3, length($0) - 3); sub(/^.*;/, "", n); next }
  /Block counts: \[/ { c = $0; sub(/.*\[/, "", c); sub(/[],].*/, "", c); if (n != "" && c + 0 > 0) print c, n; n = "" }' |
  sort -k1,1nr | awk '!s[$2]++ { print $2 }' > "$O/boot.order"
echo "ordered symbols: $(wc -l < "$O/boot.order")"
echo "== ordered build $(date +%T)"
touch crates/jdruby/src/main.rs   # the order file is not in cargo's fingerprint: relink
RUSTFLAGS="-C link-arg=-Wl,--symbol-ordering-file=$O/boot.order -C link-arg=-Wl,--no-warn-symbol-ordering" \
  CARGO_TARGET_DIR="$T-ord" cargo build -q --release -p jdruby
cp "$T-ord/release/jdruby" "$O/jdruby"
readelf -p .comment "$O/jdruby" | grep -i -m1 lld || echo "WARNING: not linked by lld (ordering ignored)"
nm "$O/jdruby" | awk '{print $NF}' | sort -u > "$O/syms.txt"
echo "order symbols found in the binary: $(sort -u "$O/boot.order" | comm -12 - "$O/syms.txt" | wc -l) of $(wc -l < "$O/boot.order")"
echo "== done $(date +%T)"
