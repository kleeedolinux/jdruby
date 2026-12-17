#!/usr/bin/env bash
# ax1 lane numbers: min of 5 wall-clock runs (ms) and peak RSS (MB).
#   bash tools/quiet.sh bash bench/ax1_lane.sh <jdruby-binary>
B=$1
Y="$HOME/cmp1/ruby/bin/ruby --yjit"
OFF="JDRUBY_ARRAY_STRATEGIES=0 JDRUBY_ARRAY_SPARSE=0 JDRUBY_ARRAY_INJECT=0"
one() { # label, env, command...
  local label=$1 e=$2; shift 2
  local best=999999 rss=0
  for i in 1 2 3 4 5; do
    env $e /usr/bin/time -o /tmp/ax1_t.$$ -f "%e %M" "$@" > /dev/null 2>&1; local o; o=$(tail -1 /tmp/ax1_t.$$)
    local ms; ms=$(echo "$o" | awk '{printf "%d", $1*1000}')
    rss=$(echo "$o" | awk '{printf "%d", $2/1024}')
    [ "$ms" -lt "$best" ] && best=$ms
  done
  echo "$label ${best}ms ${rss}MB"
}
for f in array_fixnum_sum array_float_dot array_sparse_hole array_sparse array_ops; do
  one "$f jd" A=1 $B bench/micro/$f.rb
  one "$f jd-off" "$OFF" $B bench/micro/$f.rb
  one "$f jd-sparse0" JDRUBY_ARRAY_SPARSE=0 $B bench/micro/$f.rb
  one "$f jd-inject0" JDRUBY_ARRAY_INJECT=0 $B bench/micro/$f.rb
  one "$f jd-emptypack0" JDRUBY_ARRAY_EMPTY_PACK=0 $B bench/micro/$f.rb
  one "$f yjit" A=1 $Y bench/micro/$f.rb
done
echo LANE_DONE
