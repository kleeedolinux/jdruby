#!/usr/bin/env bash
# compat9: run one rspec-core spec location ($2, default the snippet_extractor end-less def
# example) under jdruby $1 and, after 25 s, dump the state of every process still alive below
# it (fds, threads, current syscall, a short strace when available).
B=$1; LOC=${2:-spec/rspec/core/formatters/snippet_extractor_spec.rb:222}; LIB=$HOME/jdruby/compat9/lib
bash ~/jdruby/compat9/tools/compat8_rspec_one.sh $B $LIB 60 $LOC > /tmp/compat9_hang.out 2>&1 &
sleep 25
for p in $(pgrep -f "seed 7 -f d"); do
  echo "== pid $p ppid $(ps -o ppid= -p $p) $(cat /proc/$p/wchan 2>/dev/null)"
  ls -l /proc/$p/fd 2>/dev/null | awk 'NF>3{print $9,$10,$11}'
  for t in /proc/$p/task/*; do echo "task $(basename $t) $(cat $t/comm) $(cat $t/wchan) sys=$(cut -d' ' -f1-4 $t/syscall)"; done
  command -v strace >/dev/null && timeout 3 strace -f -p $p 2>&1 | head -20
done
wait
cat /tmp/compat9_hang.out
