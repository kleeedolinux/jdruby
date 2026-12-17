#!/usr/bin/env python3
"""cpx3: where the samples UNDER a function go (perf script -F comm,tid,ip,sym,dso).
  zcat script.txt.gz | python3 bench/cpx3_under.py <regex> [top] [depth]
For every sample whose stack has a frame matching <regex> (innermost match), counts
  - self: the leaf physical function
  - child: the physical function called directly by the matched frame (inclusive)
  - parent: the physical function calling the matched frame (skipping plumbing)
Shares are of ALL samples.
"""
import re, sys
from collections import Counter
rx = re.compile(sys.argv[1]); top = int(sys.argv[2]) if len(sys.argv) > 2 else 20
PL = re.compile(r"call::call\b|call::call_blk|call::call_kw|call::call_public|call::call_opt|call::call_str|builtin_fast_tramp|builtin_tramp|call::invoke\b|call::dispatch\b|send_flags|jd_rt_send|vm::in_rust|vm::in_compiled|leaf\d|\{closure|core::ops|ops::function")
def clean(s):
    s = re.sub(r"\+0x[0-9a-f]+", "", s.strip()); s = re.sub(r"\s*\(/home/[^)]*\)", "", s)
    s = re.sub(r"\s*\[jd\d+_f[^\]]*\].*", "", s); return s[:110]
def phys(fr, i):
    while i < len(fr) and fr[i].endswith("(inlined)"): i += 1
    return min(i, len(fr) - 1)
tot = 0; hit = 0; cs = Counter(); cc = Counter(); cp = Counter()
def flush(fr):
    global tot, hit
    if not fr: return
    tot += 1
    m = next((i for i, f in enumerate(fr) if rx.search(f)), None)
    if m is None: return
    hit += 1
    cs[clean(fr[phys(fr, 0)])] += 1
    # child: nearest physical frame inside the match
    k = m - 1
    while k >= 0 and fr[k].endswith("(inlined)"): k -= 1
    cc[clean(fr[k]) if k >= 0 else "<self>"] += 1
    p = phys(fr, m) + 1
    while p < len(fr) and (fr[p].endswith("(inlined)") or PL.search(fr[p])): p += 1
    cp[clean(fr[p]) if p < len(fr) else "<top>"] += 1
fr = []
for line in sys.stdin:
    if not line.strip() or not line.startswith((" ", "\t")):
        flush(fr); fr = []; continue
    parts = line.strip().split(None, 1); fr.append(parts[1].strip() if len(parts) > 1 else "?")
flush(fr)
print(f"under /{sys.argv[1]}/: {hit} of {tot} samples = {100.0 * hit / max(tot, 1):.2f}%")
for name, c in (("self", cs), ("child", cc), ("parent", cp)):
    print(f"-- {name}")
    for k, n in c.most_common(top):
        print(f"  {100.0 * n / tot:6.2f}%  {k}")
