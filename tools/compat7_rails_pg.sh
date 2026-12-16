#!/usr/bin/env bash
# compat7: activerecord on PostgreSQL with frozen dir $1, tag $2 -> ~/jdruby/rails-suite-<tag>-pg/
# (as compat6_rails_pg.sh; private Rails copy ~/compat7w/rails-pg, gem home ~/compat7w/gems,
# CRuby column for every JDRuby-failing file).   bash tools/compat7_rails_pg.sh <frozen dir> <tag>
D=$1; TAG=$2
ROOT="$D"
R=~/jdruby/rails-suite-$TAG-pg
SRC=~/compat7w/rails-pg
rm -rf "$SRC" "$R"; mkdir -p "$R"; cp -a ~/jdruby/ext/rails "$SRC"
export RAILS_SRC=$SRC JD=$D/jdruby GEM_HOME=$HOME/compat7w/gems GEM_PATH=$HOME/compat7w/gems
ARCONN=postgresql OUT=$R/activerecord TMO=${TMO:-400} bash "$ROOT/tools/gem_rails_suite.sh" activerecord 'test/cases/adapters/postgresql/**/*_test.rb' | tail -1 > "$R/totals.txt"
awk '$2 != "rc=0" || $5 > 0 || $6 > 0' "$R/activerecord/summary.txt" | while read -r f rc runs asr fl er sk; do
  cr=$(ARCONN=postgresql TMO=600 bash "$ROOT/tools/compat4_rails_one.sh" ruby activerecord "$f" 2>&1 < /dev/null | grep -aE "[0-9]+ runs, [0-9]+ assertions" | tail -1)
  echo "activerecord $f | jd: $runs $asr ${fl}F ${er}E ($rc) | cr: ${cr:-no summary}"
done > "$R/cruby_column.txt"
echo done >> "$R/totals.txt"
