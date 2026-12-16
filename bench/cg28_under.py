#!/usr/bin/env python3
"""cg28: what runs under frames matching <frame-regex> (self time of the leaf
functions of samples that have such a frame on the stack).
  perf script -F comm,tid,ip,sym,dso ... | python3 bench/cg28_under.py <comm-regex> <frame-regex> [top]"""
import re, sys
from collections import Counter

comm_re = re.compile(sys.argv[1]); fr_re = re.compile(sys.argv[2])
top = int(sys.argv[3]) if len(sys.argv) > 3 else 30
tot = 0; hit = 0; leaf = Counter(); child = Counter()

def flush(comm, frames):
    global tot, hit
    if comm is None or not comm_re.search(comm) or not frames:
        return
    tot += 1
    for i, f in enumerate(frames):
        if fr_re.search(f):
            hit += 1
            leaf[frames[0][:120]] += 1
            child[(frames[i - 1] if i > 0 else "<self>")[:120]] += 1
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
print(f"samples {tot}, under {sys.argv[2]}: {hit} ({100.0 * hit / max(tot, 1):.2f}%)")
print("leaf self:")
for k, n in leaf.most_common(top):
    print(f"  {100.0 * n / tot:6.2f}%  {k}")
print("direct callees of the (innermost) matching frame:")
for k, n in child.most_common(top):
    print(f"  {100.0 * n / tot:6.2f}%  {k}")
