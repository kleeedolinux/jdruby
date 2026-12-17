#!/usr/bin/env bash
# al3: per-kind site tables (JDRUBY_ALLOC_STATS_KIND) for several kinds in parallel.
#   SLOT=.. BIN=.. bash bench/al3_kinds.sh TAG KIND...
TAG=$1; shift
for k in "$@"; do
  t=${TAG}_$(echo "$k" | tr -c 'A-Za-z0-9' _)
  JDENV="JDRUBY_ALLOC_STATS_KIND=$k" bash $SLOT/bench/al3_alloc.sh $BIN $t > $HOME/al3w/$t.log 2>&1 &
  sleep 20
done
wait
for k in "$@"; do
  t=${TAG}_$(echo "$k" | tr -c 'A-Za-z0-9' _)
  O=$HOME/al3w/alloc-$t
  echo "=== $k"; cat $HOME/al3w/$t.log
  python3 $SLOT/bench/al3_table.py $O/jd0 $O/jd20 /dev/null $O/jd20 40 | sed -n '/^BY SITE top 40 by jd/,$p'
done
echo KINDS_DONE
