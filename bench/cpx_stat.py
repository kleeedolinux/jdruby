#!/usr/bin/env python3
"""cpx: per-request view of a `perf stat -x,` file.  cpx_stat.py stat.csv <requests>"""
import sys

path, n = sys.argv[1], max(int(sys.argv[2]), 1)
v = {}
for line in open(path):
    p = line.strip().split(",")
    if len(p) < 3 or line.startswith("#"):
        continue
    try:
        v[p[2]] = float(p[0])
    except ValueError:
        pass
print(f"requests {n}")
for k, x in v.items():
    unit = " ms" if k == "task-clock" else ""
    print(f"  {k:28s} {x / n:14.1f}{unit} /request")
cu, iu = v.get("cycles:u"), v.get("instructions:u")
ck, ik = v.get("cycles:k"), v.get("instructions:k")
if cu and iu:
    print(f"  user IPC {iu / cu:.2f}   kernel IPC {(ik / ck) if ck and ik else 0:.2f}   kernel share of cycles {100 * (ck or 0) / (cu + (ck or 0)):.1f}%")
