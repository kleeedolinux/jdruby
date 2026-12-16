#!/usr/bin/env bash
# compat5: CRuby column for a Rails rerun: every file that failed/errored (or had no summary)
# under JDRuby in ~/jdruby/rails-suite-$1 is run under CRuby (~/cmp1) the same way.
# Prints "<component> <file> | jd: <runs> <assert> <F> <E> | cr: <summary line>".
TAG=$1
R=~/jdruby/rails-suite-$TAG
cd "$(dirname "$0")/.." || exit 1
for S in ${COMPS:+$(for c in $COMPS; do echo $R/$c/summary.txt; done)} ${COMPS:-$R/*/summary.txt}; do
  [ -f "$S" ] || continue
  C=$(basename "$(dirname "$S")")
  awk '$2 != "rc=0" || $5 > 0 || $6 > 0' "$S" | while read -r f rc runs asr fl er sk; do
    ar=""; [ "$C" = activerecord ] && ar=sqlite3
    cr=$(ARCONN=$ar TMO=600 bash tools/compat4_rails_one.sh ruby "$C" "$f" 2>&1 < /dev/null | grep -aE "[0-9]+ runs, [0-9]+ assertions" | tail -1)
    echo "$C $f | jd: $runs $asr ${fl}F ${er}E ($rc) | cr: ${cr:-no summary}"
  done
done
