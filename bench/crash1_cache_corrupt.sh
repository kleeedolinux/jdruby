#!/usr/bin/env bash
# crash1: corrupt every on-disk cache entry (HIR .hir, per-def .defs, JIT .o)
# in many ways; each later run must print the same output and exit 0.
#   bash bench/crash1_cache_corrupt.sh <jdruby> [rounds]
# Prints "cache_corrupt: <bad> bad of <runs>" (+ the failing cases).
set -u
JD="$1"; R="${2:-6}"
T="$(mktemp -d /tmp/crash1_cc.XXXX)"
export XDG_CACHE_HOME="$T/cache"
mkdir -p "$T/lib"
cat_lib() {
  printf '%s\n' 'module CC' '  def self.fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)' \
    '  def self.word(i) = "w#{i}" * 2' \
    '  def self.sum(a) = a.inject(0) { |s, x| s + x }'
  # a big file: lazy defs + HIR cache apply only above a size threshold
  for i in $(seq 300); do printf '  def self.m%s(x)\n    y = x * %s + "%s".size\n    [y, y.to_s, { k: y }]\n  end\n' "$i" "$i" "$i"; done
  echo 'end'
}
cat_lib > "$T/lib/cc.rb"
printf '%s\n' "require '$T/lib/cc'" 'r = 0' '400.times { |i| r += CC.fib(15) + CC.word(i).size + CC.sum([i, 1, 2]) + CC.m7(i)[0] + CC.m200(i)[1].size }' 'sleep 0.3' 'puts r' > "$T/main.rb"
# default tier (lazy defs: .hir + .defs) and tier 2 (no lazy defs: JIT .o)
run() {
  timeout 120 "$JD" "$T/main.rb" > "$T/out" 2> "$T/err"; local a=$?
  JDRUBY_TIER=2 timeout 120 "$JD" "$T/main.rb" >> "$T/out" 2>> "$T/err"; local b=$?
  [ $a = 0 ] && echo $b || echo $a
}
rc=$(run); want="$(cat "$T/out")"
[ "$rc" = 0 ] || { echo "cache_corrupt: baseline run failed rc=$rc"; cat "$T/err"; exit 1; }
run >/dev/null; run >/dev/null   # warm: every cache written
files=$(find "$XDG_CACHE_HOME" -type f \( -name '*.hir' -o -name '*.defs' -o -name '*.o' \))
echo "cache files: $(echo "$files" | grep -c .) (hir $(echo "$files" | grep -c '\.hir$'), defs $(echo "$files" | grep -c '\.defs$'), o $(echo "$files" | grep -c '\.o$'))"
bad=0; n=0
mkdir -p "$T/save"; cp -a "$XDG_CACHE_HOME" "$T/save/"
for f in $files; do
  sz=$(stat -c %s "$f")
  for k in $(seq "$R"); do
    for mode in trunc flip zero garbage; do
      rm -rf "$XDG_CACHE_HOME"; cp -a "$T/save/cache" "$XDG_CACHE_HOME"
      off=$(( (sz * k) / (R + 1) ))
      case $mode in
        trunc) truncate -s "$off" "$f" ;;
        flip) printf '\x5a' | dd of="$f" bs=1 seek="$off" conv=notrunc status=none ;;
        zero) dd if=/dev/zero of="$f" bs=1 seek="$off" count=64 conv=notrunc status=none ;;
        garbage) head -c 4096 /dev/urandom | dd of="$f" bs=1 seek="$off" conv=notrunc status=none ;;
      esac
      n=$((n+1)); rc=$(run)
      if [ "$rc" != 0 ] || [ "$(cat "$T/out")" != "$want" ]; then
        bad=$((bad+1)); echo "FAIL $(basename "$f") $mode@$off rc=$rc: $(head -c 300 "$T/err")"
      fi
    done
  done
done
echo "cache_corrupt: $bad bad of $n"
rm -rf "$T"
