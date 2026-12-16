#!/usr/bin/env python3
# rt25: live mimalloc bytes by call site from rt25_mi.bt events (sampled
# 1/64 by address: totals are scaled x64).
#   python3 rt25_mi.py <events.txt> [depth]
import re, sys
from collections import defaultdict

depth = int(sys.argv[2]) if len(sys.argv) > 2 else 4
SKIP = re.compile(r"mi_|alloc::|__rust|RawVec|<alloc|hashbrown::raw|core::ptr|_ZN5alloc|__rdl|realloc|grow_one|reserve|finish_grow|do_reserve|Vec<|::alloc|::with_capacity|::clone|to_vec|to_owned")
live = {}
cur = None
def site(frames):
    out = []
    for f in frames:
        f = re.sub(r"^\s*[0-9a-f]+\s+", "", f).strip()
        f = re.sub(r"\+\d+$", "", f)
        f = re.sub(r"::h[0-9a-f]{16}$", "", f)
        if not out and SKIP.search(f):
            continue
        out.append(f[:90])
        if len(out) >= depth:
            break
    return " <- ".join(out) or "?"
frames = []
def flush():
    global cur, frames
    if cur is not None:
        live[cur[0]] = (cur[1], site(frames))
    cur = None
    frames = []
for l in open(sys.argv[1], errors="replace"):
    if l.startswith("A "):
        flush()
        p = l.split()
        cur = (p[1], int(p[2]))
    elif l.startswith("F "):
        flush()
        live.pop(l.split()[1], None)
    elif l.strip() and cur is not None:
        frames.append(l)
flush()
by = defaultdict(lambda: [0, 0])
for sz, s in live.values():
    by[s][0] += sz
    by[s][1] += 1
tot = sum(v[0] for v in by.values())
print(f"live sampled x64: {tot * 64 / 1048576:.1f} MB in {len(live) * 64} allocations")
for s, (b, n) in sorted(by.items(), key=lambda kv: -kv[1][0])[:45]:
    print(f"{b * 64 / 1048576:7.2f} MB {n * 64:8d}  {s}")
