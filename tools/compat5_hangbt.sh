#!/usr/bin/env bash
# compat5: run a command (in $W or cwd), after $S seconds (default 20) print gdb backtraces of
# every thread of the newest process whose command line contains "jdruby", then kill it.
#   S=20 W=dir bash tools/compat5_hangbt.sh <cmd...>
S=${S:-20}
[ -n "$W" ] && cd "$W"
"$@" > /tmp/c5hang.out 2>&1 &
P=$!
for i in $(seq 1 $S); do kill -0 $P 2>/dev/null || break; sleep 1; done
if kill -0 $P 2>/dev/null; then
  J=$P
  echo "HUNG pid=$J"
  sudo -n timeout 60 gdb -q -batch -p "$J" -ex "thread apply all bt 25" 2>&1 | grep -E "^#|^Thread" | cut -c1-170 | grep -v "std::\|core::\|alloc::" | head -60
  kill -9 $P 2>/dev/null; pkill -9 -P $P 2>/dev/null
else
  echo "exited"
fi
tail -15 /tmp/c5hang.out
