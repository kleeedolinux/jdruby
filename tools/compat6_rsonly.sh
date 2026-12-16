#!/usr/bin/env bash
# compat6: JDRuby-only failing examples of an rspec log pair (rspec ./x_spec.rb:N lines).
#   bash tools/compat6_rsonly.sh <dir> <name>    (<dir>/<name>.cruby.log vs .jdruby.log)
D=$1; N=$2
for w in cruby jdruby; do grep -a "^rspec " $D/$N.$w.log | sed "s/ #.*//" | sort -u > /tmp/compat6_rs_$w.txt; done
comm -13 /tmp/compat6_rs_cruby.txt /tmp/compat6_rs_jdruby.txt
