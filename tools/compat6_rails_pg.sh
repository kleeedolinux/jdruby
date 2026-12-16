#!/usr/bin/env bash
# compat6: activerecord on PostgreSQL (local cluster, databases activerecord_unittest{,2}):
# test/cases/adapters/postgresql/**/*_test.rb under JDRuby ($JD), then every JDRuby-failing
# file under CRuby (~/cmp1) for the CRuby column. Private Rails copy (no shared sqlite files).
#   JD=<jdruby> bash tools/compat6_rails_pg.sh <tag>   -> ~/jdruby/rails-suite-<tag>-pg/
TAG=$1
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
R=~/jdruby/rails-suite-$TAG-pg
SRC=~/compat6w/rails-pg
rm -rf "$SRC" "$R"; mkdir -p "$R"; cp -a ~/jdruby/ext/rails "$SRC"
export RAILS_SRC=$SRC
ARCONN=postgresql OUT=$R/activerecord TMO=${TMO:-400} bash "$ROOT/tools/gem_rails_suite.sh" activerecord 'test/cases/adapters/postgresql/**/*_test.rb' | tail -1 > "$R/totals.txt"
awk '$2 != "rc=0" || $5 > 0 || $6 > 0' "$R/activerecord/summary.txt" | while read -r f rc runs asr fl er sk; do
  cr=$(ARCONN=postgresql TMO=600 bash "$ROOT/tools/compat4_rails_one.sh" ruby activerecord "$f" 2>&1 < /dev/null | grep -aE "[0-9]+ runs, [0-9]+ assertions" | tail -1)
  echo "activerecord $f | jd: $runs $asr ${fl}F ${er}E ($rc) | cr: ${cr:-no summary}"
done > "$R/cruby_column.txt"
echo done >> "$R/totals.txt"
