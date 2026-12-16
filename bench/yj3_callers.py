#!/usr/bin/env python3
"""yj3: who calls a hot leaf? perf.data with frame-pointer call chains.
  python3 yj3_callers.py PERF.data LEAF_REGEX [depth=4] [skip_regex] [mapfiles...]
For samples whose leaf symbol matches LEAF_REGEX, prints the most common
caller chains (first `depth` frames above the leaf, skipping frames that match
skip_regex), JIT addresses named through perf map files."""
import bisect, collections, re, subprocess, sys

data, leaf = sys.argv[1], re.compile(sys.argv[2])
depth = int(sys.argv[3]) if len(sys.argv) > 3 else 4
skip = re.compile(sys.argv[4]) if len(sys.argv) > 4 and sys.argv[4] else None
ents = []
for p in sys.argv[5:]:
    for l in open(p, errors="replace"):
        f = l.rstrip("\n").split(" ", 2)
        if len(f) == 3:
            ents.append((int(f[0], 16), int(f[1], 16), f[2]))
ents.sort()
starts = [e[0] for e in ents]


def name(ip, sym, dso):
    sym = re.sub(r"\+0x[0-9a-f]+$", "", sym)
    if sym in ("[unknown]", "") or "memfd" in dso or "anon" in dso:
        i = bisect.bisect_right(starts, ip) - 1
        if i >= 0 and ip < ents[i][0] + ents[i][1]:
            return ents[i][2]
        return "[jit?]" if "memfd" not in dso else "[baseline?]"
    return sym


out = subprocess.run(["perf", "script", "--no-inline", "-i", data, "-F", "ip,sym,dso"], capture_output=True, text=True, errors="replace").stdout
chains = collections.Counter()
total = hits = 0
stack = []


def flush():
    global total, hits
    if not stack:
        return
    total += 1
    if leaf.search(stack[0]):
        hits += 1
        up = [s for s in stack[1:] if not (skip and skip.search(s))][:depth]
        chains[" <- ".join(up)] += 1


for l in out.splitlines():
    s = l.strip()
    if not s:
        flush()
        stack = []
        continue
    m = re.match(r"^([0-9a-f]+)\s+(.*?)\s*\(([^()]*)\)$", s)
    if m:
        stack.append(name(int(m.group(1), 16), m.group(2), m.group(3)))
flush()
print(f"{hits} of {total} samples ({100 * hits / max(total, 1):.1f}%) have a leaf matching {sys.argv[2]}")
for c, n in chains.most_common(40):
    print(f"  {100 * n / max(total, 1):5.2f}%  {c[:400]}")
