#!/usr/bin/env bash
# compat5: run each test-unit test file alone under JDRuby ($1) and CRuby; print summaries.
B=${1:-$CARGO_TARGET_DIR/release/jdruby}
cd ~/jdruby/c5src/tu || exit 1
for f in test/test-*.rb test/*/test-*.rb test/*/*/test-*.rb; do
  [ -f "$f" ] || continue
  c=$(timeout 300 ~/jdruby/ref/bin/ruby -Ilib -Itest test/run.rb "$f" 2>&1 | grep -E "tests, .*assertions" | tail -1)
  j=$(timeout 600 "$B" -Ilib -Itest test/run.rb "$f" > /tmp/c5tu_one.txt 2>&1; echo "rc=$?"; grep -E "tests, .*assertions" /tmp/c5tu_one.txt | tail -1)
  j=$(echo $j)
  case "$j" in *"$c"*) ;; *) echo "DIFF $f | CR: $c | JD: $j" ;; esac
done
echo EACH_DONE
