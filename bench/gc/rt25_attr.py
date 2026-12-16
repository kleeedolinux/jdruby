#!/usr/bin/env python3
# rt25: memory attribution from rt25_run.sh snapshots.
#   python3 rt25_attr.py <outdir>
# Per snapshot (boot/warm/peak/idle): Rss MB by mapping kind: gc (anon inside
# the JDGC block ranges of the matching `JDGC memsnap` line), anon_rw (other
# anonymous rw: mimalloc, Rust heap, large objects), stack (rw anon right
# after a ---p guard, [stack]), code_anon (anon r-x: JIT), file (mapped
# files), heap ([heap] brk), plus the memsnap fields.
import os, re, sys

out = sys.argv[1]
log = open(os.path.join(out, "server.log"), errors="replace").read().splitlines()
snaps = [l for l in log if l.startswith("JDGC memsnap")]
order = []
p = os.path.join(out, "snaps.txt")
if os.path.exists(p):
    for l in open(p):
        t, n = l.split()
        order.append((t, int(n)))

def ranges_of(line):
    m = re.search(r"ranges=(\S*)", line)
    rs = []
    if m and m.group(1):
        for r in m.group(1).split(","):
            a, b = r.split("-")
            rs.append((int(a, 16), int(b, 16)))
    return rs

def overlap(lo, hi, rs):
    return sum(max(0, min(hi, b) - max(lo, a)) for a, b in rs)

def parse(path, rs):
    cat = {}
    prev_guard_end = None
    cur = None
    def add(c, kb):
        cat[c] = cat.get(c, 0) + kb
    ents = []
    for l in open(path, errors="replace"):
        m = re.match(r"^([0-9a-f]+)-([0-9a-f]+) (\S+) \S+ \S+ (\d+)\s*(.*)$", l)
        if m:
            cur = [int(m.group(1), 16), int(m.group(2), 16), m.group(3), int(m.group(4)), m.group(5).strip(), 0]
            ents.append(cur)
        elif l.startswith("Rss:") and cur is not None:
            cur[5] = int(l.split()[1])
    prev = None
    for lo, hi, perm, ino, name, rss in ents:
        if name == "[heap]":
            c = "heap"
        elif name.startswith("[stack"):
            c = "stack"
        elif ino != 0 or name.startswith("/"):
            c = "file"
        elif "x" in perm:
            c = "code_anon"
        elif perm.startswith("rw"):
            ov = overlap(lo, hi, rs)
            if ov > 0:
                g = rss * ov // (hi - lo)
                add("gc", g)
                rss -= g
                c = "anon_rw"
            elif prev is not None and prev[2] == "---p" and prev[1] == lo and hi - lo <= 16 << 20:
                c = "stack"
            else:
                c = "anon_rw"
        else:
            c = "other"
        add(c, rss)
        prev = (lo, hi, perm)
    return cat

for t, n in order:
    sm = os.path.join(out, "smaps." + t)
    if not os.path.exists(sm):
        continue
    line = snaps[n] if n < len(snaps) else ""
    cat = parse(sm, ranges_of(line))
    tot = sum(cat.values())
    fields = " ".join(f"{k}={v/1024:.1f}" for k, v in sorted(cat.items()))
    ms = re.sub(r" ranges=\S*", "", line).replace("JDGC memsnap ", "")
    print(f"attr {t:5s} total={tot/1024:.1f} {fields} | {ms}")
