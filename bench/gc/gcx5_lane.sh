#!/usr/bin/env bash
# gcx5: lane measurements of a frozen dir made by gcx5_go.sh.
#   bash bench/gc/gcx5_lane.sh <~/gcx5w/tag> <rounds> ["name:VAR=val ..." ...]
# ab.txt: Rails server, <rounds> interleaved rounds, default vs the variants
# (req/s, gc_time, pause p99/p999, peak RSS). micro.txt: peak RSS + wall,
# best of 5, JDRuby vs YJIT for the memory benchmarks.
W="${1:?dir}"; N="${2:-3}"; shift 2
T="$W/tree"; B="$W/bin/jdruby"
cd "$T" || exit 1
export JDRUBY_LIB="$T/lib:$HOME/jdruby/stdlib-4.0"
Y="$HOME/cmp1/ruby/bin/ruby"
bash bench/gc/gcx2_ab.sh "$W/bin" "$N" "def:" "$@" > "$W/ab.txt" 2>&1
echo DONE >> "$W/ab.txt"
one() { # label, command...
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
: > "$W/micro.txt"
for f in micro/array_sparse micro/array_ops micro/string_build micro/hash_ops kernels/binary_trees; do
  one "$f jd" "$B" "bench/$f.rb" >> "$W/micro.txt"
  [ -n "${GCX5_NOYJIT:-}" ] || one "$f yjit" "$Y" --yjit "bench/$f.rb" >> "$W/micro.txt"
done
echo DONE >> "$W/micro.txt"
