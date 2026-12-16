#!/usr/bin/env bash
# compat6: print the final results of a frozen binary's runs (gate, campaign, spec, Rails,
# rspec, puma, nio4r, ladder).   bash tools/compat6_collect.sh <bin dir> <spec tag> <rails tag>
F=$1; T=$2; RT=$3
echo "== binary: $(md5sum $F/jdruby)"
echo "== gate"; cat $F/gate.log
echo "== campaign"; grep -a "bad of" $F/campaign.log
echo "== ruby/spec"; grep -a TOTAL ~/jdruby/spec-runs/$T.log ~/jdruby/spec-runs/${T}w.log
echo "== rails sqlite3"; cat ~/jdruby/rails-suite-$RT/totals.txt
echo "== rails postgresql"; cat ~/jdruby/rails-suite-$RT-pg/totals.txt 2>/dev/null; cat ~/jdruby/rails-suite-$RT-pg/cruby_column.txt 2>/dev/null | head -60
echo "== rspec"; cat ~/compat6w/logs/rspec_final.txt 2>/dev/null
echo "== puma"; grep -v "| cr rc=0 \(.*\) | jd rc=0" ~/compat6w/logs/puma_final.txt 2>/dev/null; grep -c . ~/compat6w/logs/puma_final.txt 2>/dev/null
echo "== nio4r"; cat ~/compat6w/logs/nio4r_final.txt 2>/dev/null
echo "== ladder"; cat ~/compat6w/logs/ladder_final.txt 2>/dev/null
