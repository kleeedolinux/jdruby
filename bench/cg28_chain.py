#!/usr/bin/env python3
"""cg28: for samples with a frame matching <inner-regex>, count the first frame
further out (towards main) that matches <outer-regex> (e.g. who drives parsing).
  perf script ... | python3 bench/cg28_chain.py <comm-regex> <inner-regex> <outer-regex> [top]"""
import re, sys
from collections import Counter

comm_re = re.compile(sys.argv[1]); inner = re.compile(sys.argv[2]); outer = re.compile(sys.argv[3])
top = int(sys.argv[4]) if len(sys.argv) > 4 else 25
tot = 0; hit = 0; c = Counter()

def flush(comm, frames):
    global tot, hit
    if comm is None or not comm_re.search(comm) or not frames:
        return
    tot += 1
    for i, f in enumerate(frames):
        if inner.search(f):
            hit += 1
            name = next((g for g in frames[i + 1:] if outer.search(g)), "<none>")
            c[re.sub(r"\s*\(/.*\)$", "", name)[:140]] += 1
            return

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
    frames.append(re.sub(r"\+0x[0-9a-f]+", "", parts[1].strip()) if len(parts) > 1 else "?")
flush(comm, frames)
print(f"samples {tot}, with inner frame: {hit} ({100.0 * hit / max(tot, 1):.2f}%)")
for k, n in c.most_common(top):
    print(f"  {100.0 * n / tot:6.2f}%  {k}")
