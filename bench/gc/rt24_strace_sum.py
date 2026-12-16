#!/usr/bin/env python3
"""rt24: per-thread syscall time from `strace -f -T -o FILE` output.
Usage: python3 rt24_strace_sum.py FILE"""
import re
import sys
from collections import defaultdict

tot = defaultdict(float)
cnt = defaultdict(int)
pat = re.compile(r"^(\d+)\s+(?:<\.\.\. )?(\w+)(?:\(| resumed>).*<([\d.]+)>$")
for line in open(sys.argv[1], errors="replace"):
    m = pat.match(line.strip())
    if not m:
        continue
    tid, name, t = m.group(1), m.group(2), float(m.group(3))
    tot[(tid, name)] += t
    cnt[(tid, name)] += 1
for k, v in sorted(tot.items(), key=lambda kv: -kv[1])[:15]:
    print(f"tid {k[0]:>8} {k[1]:<14} {v*1000:9.1f} ms  n={cnt[k]}")
