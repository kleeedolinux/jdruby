#!/usr/bin/env python3
"""cpx3: who runs in the slow tiers. For samples whose innermost Ruby frame is tier 1
(baseline) or tier 0 (interpreter), the nearest enclosing tier-2 function (the compiled
caller that led there) and the builtin between them, if any.
  zcat script.txt.gz | python3 bench/cpx3_slow.py [top]
"""
import re, sys
from collections import Counter
top = int(sys.argv[1]) if len(sys.argv) > 1 else 30
T2 = re.compile(r"^t2:|\[jd\d+_f")
T1 = re.compile(r"memfd:jdruby-baseline|jdruby_interp::baseline::bl_op")
T0 = re.compile(r"jdruby_interp::(exec|gen)\b")
SKIP = re.compile(r"jdruby_interp::|call::invoke\b|call::dispatch\b|vm::in_|builtin_fast_tramp|builtin_tramp|call::call|send_flags|jd_rt_send|\{closure|core::ops|memfd:jdruby-baseline|\[unknown\]|call_proc|yield_|send_splat_lead")
def clean(s):
    s = re.sub(r"\+0x[0-9a-f]+", "", s.strip()); s = re.sub(r"\s*\(/home/[^)]*\)", "", s)
    s = re.sub(r"\s*\[jd\d+_f[^\]]*\].*", "", s); return s[:90]
tot = 0; slow = Counter(); by = Counter(); via = Counter()
def flush(fr):
    global tot
    if not fr: return
    tot += 1
    tier = None; j = None
    for i, f in enumerate(fr):
        if T2.search(f): tier = "t2"; break
        if T1.search(f): tier = "t1"; j = i; break
        if T0.search(f): tier = "t0"; j = i; break
    if tier in (None, "t2"): return
    slow[tier] += 1
    k = next((i for i in range(j, len(fr)) if T2.search(fr[i])), None)
    by[(tier, clean(fr[k]) if k is not None else "<no tier-2 caller>")] += 1
    # first Rust function between the slow frames and the tier-2 caller that is not plumbing
    end = k if k is not None else len(fr)
    b = next((clean(fr[i]) for i in range(end - 1, j, -1) if not fr[i].endswith("(inlined)") and not SKIP.search(fr[i])), "<direct>")
    via[(tier, b)] += 1
fr = []
for line in sys.stdin:
    if not line.strip() or not line.startswith((" ", "\t")):
        flush(fr); fr = []; continue
    parts = line.strip().split(None, 1); fr.append(parts[1].strip() if len(parts) > 1 else "?")
flush(fr)
print(f"samples {tot}; slow tiers: " + " ".join(f"{k} {100.0 * n / tot:.2f}%" for k, n in slow.items()))
for name, c in (("nearest tier-2 caller", by), ("entered through", via)):
    print(f"-- {name}")
    for (t, k), n in c.most_common(top):
        print(f"  {100.0 * n / tot:6.2f}%  {t} {k}")
