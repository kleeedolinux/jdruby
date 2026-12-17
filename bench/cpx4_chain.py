#!/usr/bin/env python3
"""cpx4: most common caller chains (incl. inlined frames) above the innermost frame
matching <regex>.  zcat script.txt.gz | python3 bench/cpx4_chain.py <regex> [top] [depth]"""
import re, sys
from collections import Counter
rx = re.compile(sys.argv[1]); top = int(sys.argv[2]) if len(sys.argv) > 2 else 15
depth = int(sys.argv[3]) if len(sys.argv) > 3 else 5
def clean(s):
    s = re.sub(r"\+0x[0-9a-f]+", "", s.strip()); s = re.sub(r"\s*\(/[^)]*\)", "", s)
    return s.replace("jdruby_runtime::", "rt::").replace("jdruby_interp::", "in::").replace("jdruby_core::", "core::")[:60]
tot = 0; c = Counter(); fr = []
def flush(fr):
    global tot
    if not fr: return
    tot += 1
    m = next((i for i, f in enumerate(fr) if rx.search(f)), None)
    if m is not None:
        c[" < ".join(clean(f) for f in fr[m:m + depth])] += 1
for line in sys.stdin:
    if not line.strip() or not line.startswith((" ", "\t")):
        flush(fr); fr = []; continue
    parts = line.strip().split(None, 1); fr.append(parts[1].strip() if len(parts) > 1 else "?")
flush(fr)
for k, n in c.most_common(top):
    print(f"{100.0 * n / max(tot, 1):6.2f}%  {k}")
