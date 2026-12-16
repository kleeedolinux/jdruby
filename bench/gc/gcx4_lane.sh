#!/usr/bin/env bash
# gcx4: lane measurements of a frozen dir made by gcx4_go.sh.
#   bash bench/gc/gcx4_lane.sh <~/gcx4w/tag>
# micro.txt: peak RSS + wall, best of 5, default vs YASSIST=0 vs YJIT for the
# large-buffer benchmarks. ab.txt: Rails server, 3 interleaved rounds,
# default vs JDRUBY_GC_YASSIST=0 JDRUBY_GC_RANGE_FAST=0.
W="${1:?dir}"; T="$W/tree"; B="$W/bin/jdruby"
cd "$T" || exit 1
export JDRUBY_LIB="$T/lib:$HOME/jdruby/stdlib-4.0"
Y="$HOME/cmp1/ruby/bin/ruby"
one() { # label, command...
  local l="$1"; shift
  local best_t=999 best_r=0
  for _ in 1 2 3 4 5; do
    o=$(bash tools/quiet.sh /usr/bin/time -f "%e %M" "$@" 2>&1 >/dev/null | tail -1)
    t=${o% *}; r=${o#* }
    if awk "BEGIN{exit !($t < $best_t)}"; then best_t=$t; fi
    [ "$r" -gt "$best_r" ] && best_r=$r
  done
  printf '%-34s %6.3f s  %4d MB\n' "$l" "$best_t" $((best_r / 1024))
}
: > "$W/micro.txt"
for f in micro/array_sparse micro/array_ops micro/string_build micro/hash_ops kernels/binary_trees micro/array_float_dot micro/array_fixnum_sum micro/alloc; do
  one "$f jd" "$B" "bench/$f.rb" >> "$W/micro.txt"
  one "$f jd-off" env JDRUBY_GC_YASSIST=0 JDRUBY_GC_RANGE_FAST=0 "$B" "bench/$f.rb" >> "$W/micro.txt"
  one "$f yjit" "$Y" --yjit "bench/$f.rb" >> "$W/micro.txt"
done
echo DONE >> "$W/micro.txt"
bash bench/gc/gcx2_ab.sh "$W/bin" 3 "def:" "off:JDRUBY_GC_YASSIST=0 JDRUBY_GC_RANGE_FAST=0" > "$W/ab.txt" 2>&1
echo DONE >> "$W/ab.txt"
