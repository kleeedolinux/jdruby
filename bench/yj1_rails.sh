#!/usr/bin/env bash
# yj1: Rails app runs, BBV off then on (box only); stats in the server log
export JD=$CARGO_TARGET_DIR/release/jdruby
export PORT=3797
i=0
for e in 0 1 0 1 1; do
  i=$((i+1))
  export W=$HOME/jdruby/yj1-rails-$i
  rm -rf "$W"
  echo "=== run $i BBV=$e load: $(cut -d' ' -f1-3 /proc/loadavg)"
  JDRUBY_BBV=$e JDRUBY_BBV_STATS=$e timeout 3600 bash tools/gem_rails_app.sh 2>&1 | grep -E "^(ok|FAIL|measure|fails)|fails:" | tr '\n' ' '
  echo
  grep -h -A18 "bbv stats" "$W"/logs/*server* 2>/dev/null | head -20
done
