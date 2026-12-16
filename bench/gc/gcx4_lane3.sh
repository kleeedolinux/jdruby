#!/usr/bin/env bash
# gcx4: final lane job of a frozen dir made by gcx4_go.sh: micro peaks/times
# (best of 5, vs YJIT) and the Rails server A/B default vs assist off,
# 3 interleaved rounds.
#   bash bench/gc/gcx4_lane3.sh <~/gcx4w/tag>
W="${1:?dir}"; T="$W/tree"; B="$W/bin/jdruby"
cd "$T" || exit 1
export JDRUBY_LIB="$T/lib:$HOME/jdruby/stdlib-4.0"
Y="$HOME/cmp1/ruby/bin/ruby"
one() {
  local l="$1"; shift
  local best_t=999 best_r=0 o t r
  for _ in 1 2 3 4 5; do
    o=$(bash tools/quiet.sh /usr/bin/time -f "%e %M" "$@" 2>&1 >/dev/null | tail -1)
    t=${o% *}; r=${o#* }
    if awk "BEGIN{exit !($t < $best_t)}"; then best_t=$t; fi
    [ "$r" -gt "$best_r" ] && best_r=$r
  done
  printf '%-34s %6.3f s  %4d MB\n' "$l" "$best_t" $((best_r / 1024))
}
bash bench/gc/gcx2_ab.sh "$W/bin" 3 "def:" "off:JDRUBY_GC_YASSIST=0 JDRUBY_GC_RANGE_FAST=0" > "$W/ab3.txt" 2>&1
echo DONE >> "$W/ab3.txt"
: > "$W/micro3.txt"
for f in micro/array_sparse micro/array_ops micro/string_build micro/hash_ops kernels/binary_trees; do
  one "$f jd" "$B" "bench/$f.rb" >> "$W/micro3.txt"
  one "$f jd-off" env JDRUBY_GC_YASSIST=0 JDRUBY_GC_RANGE_FAST=0 "$B" "bench/$f.rb" >> "$W/micro3.txt"
  one "$f yjit" "$Y" --yjit "bench/$f.rb" >> "$W/micro3.txt"
done
echo DONE >> "$W/micro3.txt"
