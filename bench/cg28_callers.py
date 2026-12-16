#!/usr/bin/env python3
"""cg28: caller / inclusive analysis of `perf script -F comm,tid,ip,sym` output.
  perf script ... | python3 bench/cg28_callers.py <comm-regex> <leaf-regex> [depth] [top]
Prints, for samples whose leaf symbol matches leaf-regex, the counts of the
caller chain (depth frames above the leaf, skipping frames that match the leaf
regex), and for all selected samples the inclusive share of a few symbols."""
import re, sys
from collections import Counter

comm_re = re.compile(sys.argv[1]); leaf_re = re.compile(sys.argv[2])
depth = int(sys.argv[3]) if len(sys.argv) > 3 else 1
top = int(sys.argv[4]) if len(sys.argv) > 4 else 40
INCL = [s for s in (sys.argv[5].split(",") if len(sys.argv) > 5 else [])]

def clean(s):
    s = re.sub(r"\+0x[0-9a-f]+$", "", s.strip())
    return s[:110]

tot = 0; hits = 0; ch = Counter(); inc = Counter()
def flush(comm, frames):
    global tot, hits
    if comm is None or not comm_re.search(comm) or not frames:
        return
    tot += 1
    for s in set(INCL):
        if any(s in f for f in frames):
            inc[s] += 1
    if leaf_re.search(frames[0]):
        hits += 1
        up = [f for f in frames[1:] if not leaf_re.search(f)][:depth]
        ch[" <- ".join(up) or "<none>"] += 1

comm = None; frames = []
for line in sys.stdin:
    if not line.strip():
        flush(comm, frames); comm = None; frames = []
        continue
    if not line.startswith((" ", "\t")):
        flush(comm, frames); frames = []
        comm = line.split()[0] if line.split() else None
        continue
    parts = line.strip().split(None, 1)
    frames.append(clean(parts[1]) if len(parts) > 1 else "?")
flush(comm, frames)
print(f"samples {tot}, leaf matches {hits} ({100.0 * hits / max(tot, 1):.2f}%)")
for k, n in ch.most_common(top):
    print(f"  {100.0 * n / max(tot, 1):6.2f}%  {k}")
for s in INCL:
    print(f"inclusive {100.0 * inc[s] / max(tot, 1):6.2f}%  {s}")
