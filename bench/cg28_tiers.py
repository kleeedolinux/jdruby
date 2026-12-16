#!/usr/bin/env python3
"""cg28: attribute every sample of `perf script -F comm,tid,ip,sym` (fp call graphs)
to the tier of the innermost Ruby code on its stack: tier 2 (t2: / [JIT] perf-map
names), tier 1 (baseline memfd code or bl_op), tier 0 (interp exec/run_n), or none
(runtime with no Ruby frame: GC thread, puma C loop...). Also prints the top
innermost tier-0/1 Ruby-less frames names when available.
  perf script ... | python3 bench/cg28_tiers.py <comm-regex>"""
import re, sys
from collections import Counter

comm_re = re.compile(sys.argv[1])
T2 = re.compile(r"^t2:|\[jd\d+_f")
T1 = re.compile(r"jdruby-baseline|jdruby_interp::baseline::bl_op|^\[unknown\]$")
T0 = re.compile(r"jdruby_interp::(exec|run_n|run_code)")
tot = 0; c = Counter(); t2n = Counter(); t1n = Counter()

def tier(frames):
    for f in frames:
        if T2.search(f):
            return "tier2", f
        if T0.search(f):
            return "tier0", f
        if "jdruby-baseline" in f or "jdruby_interp::baseline::bl_op" in f:
            return "tier1", f
    return "none", ""

def flush(comm, frames):
    global tot
    if comm is None or not comm_re.search(comm) or not frames:
        return
    tot += 1
    t, f = tier(frames)
    leaf_is_code = T2.search(frames[0]) is not None
    c[t + (" (self)" if leaf_is_code else "")] += 1
    if t == "tier2":
        t2n[re.sub(r"\s*\[jd.*", "", f)] += 1
    elif t == "tier1":
        t1n[f] += 1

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
    frames.append(re.sub(r"\+0x[0-9a-f]+$", "", parts[1].strip()) if len(parts) > 1 else "?")
flush(comm, frames)
print(f"samples {tot}")
for k, n in c.most_common():
    print(f"  {100.0 * n / tot:6.2f}%  {k}")
print("top tier-2 functions (innermost, inclusive of runtime callees)")
for k, n in t2n.most_common(25):
    print(f"  {100.0 * n / tot:6.2f}%  {k[:120]}")
print("top tier-1 innermost frames")
for k, n in t1n.most_common(30):
    print(f"  {100.0 * n / tot:6.2f}%  {k[:140]}")
