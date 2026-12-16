#!/usr/bin/env python3
# rt25: live mimalloc bytes by call site from rt25_mi.bt's exit maps
# (@sz[ptr]: size, @st[ptr]: stack; sampled 1/64 by address: x64).
#   python3 rt25_mi.py <bpftrace-output> [depth]
import re, sys
from collections import defaultdict

depth = int(sys.argv[2]) if len(sys.argv) > 2 else 4
SKIP = re.compile(r"mi_|alloc::|__rust|RawVec|<alloc|hashbrown|core::ptr|_ZN5alloc|__rdl|realloc|grow_one|reserve|finish_grow|do_reserve|Vec<|::alloc|with_capacity|clone|to_vec|to_owned|5alloc|from_iter|collect|extend|push")
sz, st = {}, {}
cur = None
for l in open(sys.argv[1], errors="replace"):
    m = re.match(r"^@sz\[(\d+)\]: (\d+)", l)
    if m:
        sz[m.group(1)] = int(m.group(2))
        cur = None
        continue
    m = re.match(r"^@st\[(\d+)\]:", l)
    if m:
        cur = m.group(1)
        st[cur] = []
        continue
    if cur is not None and l.startswith((" ", "\t")) and l.strip():
        st[cur].append(l.strip())
    elif not l.strip():
        cur = None

def site(frames):
    out = []
    for f in frames:
        f = re.sub(r"\+\d+$", "", f)
        f = re.sub(r"17h[0-9a-f]{16}E$", "", f)
        if not out and SKIP.search(f):
            continue
        out.append(f[:100])
        if len(out) >= depth:
            break
    return " <- ".join(out) or "?"

by = defaultdict(lambda: [0, 0])
for p, s in sz.items():
    k = site(st.get(p, []))
    by[k][0] += s
    by[k][1] += 1
tot = sum(v[0] for v in by.values())
print(f"live sampled x64: {tot * 64 / 1048576:.1f} MB in {len(sz) * 64} allocations")
for s, (b, n) in sorted(by.items(), key=lambda kv: -kv[1][0])[:50]:
    print(f"{b * 64 / 1048576:7.2f} MB {n * 64:8d}  {s}")
