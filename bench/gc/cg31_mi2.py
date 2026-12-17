#!/usr/bin/env python3
# cg31: rt25_mi.bt live set, broken down to source lines: first non-allocator
# frame (symbol+offset) resolved with addr2line -i against the binary.
#   python3 cg31_mi2.py <events> <binary> [top=60] [filter-regex]
import re, subprocess, sys
from collections import defaultdict
ev, binp = sys.argv[1], sys.argv[2]
top = int(sys.argv[3]) if len(sys.argv) > 3 else 60
flt = re.compile(sys.argv[4]) if len(sys.argv) > 4 else None
SKIP = re.compile(r"mi_|alloc::|__rust|RawVec|<alloc|hashbrown|core::ptr|_ZN5alloc|__rdl|realloc|grow_one|reserve|finish_grow|do_reserve|Vec<|::alloc|with_capacity|clone|to_vec|to_owned|5alloc|from_iter|collect|extend|push|_ZN4core|NtCs8uuN1nrGffB_4core")
sz, st, cur = {}, {}, None
for l in open(ev, errors="replace"):
    m = re.match(r"^@sz\[(\d+)\]: (\d+)", l)
    if m:
        sz[m.group(1)] = int(m.group(2)); cur = None; continue
    m = re.match(r"^@st\[(\d+)\]:", l)
    if m:
        cur = m.group(1); st[cur] = []; continue
    if cur is not None and l.startswith((" ", "\t")) and l.strip():
        st[cur].append(l.strip())
    elif not l.strip():
        cur = None
syms = {}
for l in subprocess.run(["nm", "--defined-only", binp], capture_output=True, text=True).stdout.splitlines():
    p = l.split()
    if len(p) == 3:
        syms.setdefault(p[2], int(p[0], 16))
def frame(fr):
    for f in fr:
        g = re.sub(r"17h[0-9a-f]{16}E", "", f)
        if SKIP.search(g):
            continue
        return f
    return "?"
by = defaultdict(lambda: [0, 0])
import os
MINSZ = int(os.environ.get("MINSZ", "0"))
for p, s in sz.items():
    if s < MINSZ:
        continue
    f = frame(st.get(p, []))
    if flt and not flt.search(f):
        continue
    by[f][0] += s; by[f][1] += 1
items = sorted(by.items(), key=lambda kv: -kv[1][0])[:top]
addrs = []
for f, _ in items:
    m = re.match(r"^(\S+)\+(\d+)$", f)
    a = None
    if m and m.group(1) in syms:
        a = syms[m.group(1)] + int(m.group(2)) - 1
    addrs.append(a)
q = [hex(a) for a in addrs if a is not None]
res = subprocess.run(["addr2line", "-i", "-e", binp] + q, capture_output=True, text=True).stdout.splitlines() if q else []
# -i prints a variable number of lines per address: re-run one by one for safety
loc = {}
for a in set(a for a in addrs if a is not None):
    out = subprocess.run(["addr2line", "-i", "-e", binp, hex(a)], capture_output=True, text=True).stdout.split()
    out = [x for x in out if "/rustc/" not in x and "registry/src" not in x and "aot.rs:14" not in x]
    loc[a] = " < ".join(re.sub(r".*/crates/", "", x) for x in out[:3])
tot = sum(v[0] for v in by.values())
print(f"live x64 {tot * 64 / 1048576:.1f} MB")
for (f, (b, n)), a in zip(items, addrs):
    print(f"{b * 64 / 1048576:7.2f} MB {n * 64:8d} avg {b // max(n, 1):6d}  {loc.get(a, f[:90])}")
