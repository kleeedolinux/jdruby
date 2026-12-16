#!/usr/bin/env bash
# compat1: rack's spec files one per process under jdruby (and CRuby with REF=1): rc, time, summary
B=${1:-$HOME/jdruby/compat1-bin4/jdruby}
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
W=$(mktemp -d /tmp/compat1_rackf.XXXX); cp -a ~/jdruby/ext/rack/. "$W/"; cd "$W" || exit 1
for f in test/spec_*.rb; do
  s=$(date +%s)
  if [ -n "$REF" ]; then
    GEM_HOME=~/cmp1/gems GEM_PATH=~/cmp1/gems timeout 60 ~/cmp1/ruby/bin/ruby -Ilib -Itest "$f" > one.log 2>&1
  else
    GEM_HOME=~/jdruby/gems-test/home GEM_PATH=~/jdruby/gems-test/home JDRUBY_LIB=$ROOT/lib:$HOME/jdruby/stdlib-4.0 timeout 60 "$B" -Ilib -Itest "$f" > one.log 2>&1
  fi
  echo "$? $(( $(date +%s) - s ))s $f $(grep -aE '^[0-9]+ runs' one.log | tail -1)"
done
cd /; rm -rf "$W"
