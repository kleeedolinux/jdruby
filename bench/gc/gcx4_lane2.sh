#!/usr/bin/env bash
# gcx4: Rails lane A/B of the large-allocation assist threshold on one frozen
# dir made by gcx4_go.sh (3 interleaved rounds), then the micro peaks.
#   bash bench/gc/gcx4_lane2.sh <~/gcx4w/tag>
W="${1:?dir}"; T="$W/tree"; B="$W/bin/jdruby"
cd "$T" || exit 1
export JDRUBY_LIB="$T/lib:$HOME/jdruby/stdlib-4.0"
bash bench/gc/gcx2_ab.sh "$W/bin" 3 "def:" "min1m:JDRUBY_GC_YASSIST_MIN_KB=1024" "min4m:JDRUBY_GC_YASSIST_MIN_KB=4096" "off:JDRUBY_GC_YASSIST=0 JDRUBY_GC_RANGE_FAST=0" > "$W/ab2.txt" 2>&1
echo DONE >> "$W/ab2.txt"
: > "$W/micro2.txt"
for f in micro/array_sparse micro/array_ops micro/hash_ops micro/string_build; do
  for v in "X=1" "JDRUBY_GC_YASSIST_MIN_KB=1024" "JDRUBY_GC_YASSIST=0"; do
    best=0
    for _ in 1 2 3; do
      r=$(env $v /usr/bin/time -f "%M" "$B" "bench/$f.rb" 2>&1 >/dev/null | tail -1)
      [ "$r" -gt "$best" ] && best=$r
    done
    printf '%-22s %-32s %4d MB\n' "$f" "$v" $((best / 1024)) >> "$W/micro2.txt"
  done
done
echo DONE >> "$W/micro2.txt"
