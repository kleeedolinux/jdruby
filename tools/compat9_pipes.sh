#!/usr/bin/env bash
# compat9: pipe fds held per process of this user, grouped by command line (top 25), plus the
# pipe size a fresh pipe gets now (F_GETPIPE_SZ via CRuby).
for p in /proc/[0-9]*; do
  n=$(ls -l $p/fd 2>/dev/null | grep -c pipe:)
  [ "$n" -gt 0 ] || continue
  echo "$n $(basename $p) $(ps -o etime= -p $(basename $p) | tr -d ' ') $(tr '\0' ' ' < $p/cmdline | cut -c1-110)"
done | sort -rn > /tmp/compat9_pipes.txt
echo "total pipe fds: $(awk '{s+=$1} END{print s}' /tmp/compat9_pipes.txt) in $(wc -l < /tmp/compat9_pipes.txt) processes"
awk '{c=$4; for(i=5;i<=6;i++) c=c" "$i; n[c]+=$1; k[c]++} END{for(c in n) print n[c], k[c]"x", c}' /tmp/compat9_pipes.txt | sort -rn | head -25
echo "pipe size now: $($HOME/jdruby/ref/bin/ruby -e 'r,w=IO.pipe; p r.fcntl(1032)')"
