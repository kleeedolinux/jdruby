#!/usr/bin/env bash
# compat5: run test-unit 3.7.5's own suite with CRuby and with JDRuby ($1 = jdruby binary).
B=${1:-$CARGO_TARGET_DIR/release/jdruby}
cd ~/jdruby/c5src/tu || exit 1
echo "== CRuby"; timeout 900 ~/jdruby/ref/bin/ruby -Ilib test/run.rb > /tmp/c5tu_cr.txt 2>&1; tail -3 /tmp/c5tu_cr.txt
echo "== JDRuby"; timeout 1800 "$B" -Ilib test/run.rb > /tmp/c5tu_jd.txt 2>&1; echo rc=$?; tail -3 /tmp/c5tu_jd.txt
