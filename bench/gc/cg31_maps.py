#!/usr/bin/env python3
# cg31: RSS / Private_Dirty / Shared by mapped file from a /proc/PID/smaps dump.
#   python3 cg31_maps.py <smaps>
import re, sys
from collections import defaultdict
agg = defaultdict(lambda: [0, 0, 0])
cur = None
for l in open(sys.argv[1], errors="replace"):
    if re.match(r"^[0-9a-f]+-[0-9a-f]+ ", l):
        p = l.split()
        cur = (p[5] if len(p) > 5 else "[anon]") + " " + p[1]
        continue
    m = re.match(r"^(Rss|Private_Dirty|Shared_Clean):\s+(\d+)", l)
    if m and cur:
        i = {"Rss": 0, "Private_Dirty": 1, "Shared_Clean": 2}[m.group(1)]
        agg[cur][i] += int(m.group(2))
tot = sum(v[0] for v in agg.values())
print(f"total rss {tot/1024:.1f} MB")
for k, v in sorted(agg.items(), key=lambda kv: -kv[1][0])[:40]:
    print(f"{v[0]/1024:7.2f} dirty {v[1]/1024:6.2f} shclean {v[2]/1024:6.2f}  {k}")
