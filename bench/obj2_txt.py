#!/usr/bin/env python3
"""obj2: attribute heaptrack_print -m 0 leak entries (live at exit) to jdruby source sites.
usage: obj2_txt.py ht.txt total_leaked_bytes [top]
A frame line looks like 'func\n  at path:line\n  in obj'. Owner = first frame (from the allocation)
whose path is in crates/ and not an allocator shim; second key = file only."""
import sys, re, collections

UNIT = {"": 1, "K": 1 << 10, "M": 1 << 20, "G": 1 << 30, "B": 1}
def size(s):
    m = re.match(r"([\d.]+)([KMGB]?)", s)
    return float(m.group(1)) * UNIT[m.group(2)]

GENERIC = re.compile(r"crates/jdruby/src/aot.rs|crates/jdruby-gc/src/|crates/jdruby-runtime/src/buf.rs")
import os
DEPTH = int(os.environ.get("DEPTH", "3"))

def main():
    path = sys.argv[1]; total = float(sys.argv[2]); top = int(sys.argv[3]) if len(sys.argv) > 3 else 60
    lines = open(path, errors="replace").read().split("\n")
    i = 0
    try:
        i = lines.index("MEMORY LEAKS") + 1
    except ValueError:
        pass
    entries = []
    cur = None
    for ln in lines[i:]:
        m = re.match(r"^([\d.]+[KMGB]?) leaked over (\d+) calls from", ln)
        if m:
            cur = [size(m.group(1)), []]; entries.append(cur); continue
        if cur is None: continue
        s = ln.strip()
        if s.startswith("at "):
            cur[1].append([s[3:], prev])
        elif ln.startswith("  ") and not ln.startswith("    ") and not s.startswith("and "):
            prev = s
        if ln.startswith("  and ") and "other places" in ln:
            pass
    by_site = collections.Counter(); by_file = collections.Counter(); by_crate = collections.Counter()
    gc_heap = 0; seen = 0
    for sz, frames in entries:
        seen += sz
        site = None; gcflag = False
        chain = []
        for loc, fn in frames:
            if "jdruby-gc/src/" in loc: gcflag = True
            if "/crates/" in loc or loc.startswith("crates/"):
                if GENERIC.search(loc): continue
                chain.append((loc.split("crates/", 1)[1], fn.split("::")[-1][:50]))
                if len(chain) >= DEPTH: break
        if chain:
            site = (chain[0][0], " <- ".join(f"{c[1]}@{c[0].rsplit('/',1)[-1]}" for c in chain))
        if site is None:
            # native library or unresolved
            lib = "?"
            for loc, fn in frames:
                lib = fn[:60]; break
            site = ("[native/other] " + lib, "")
        if gcflag:
            site = ("[gc-heap] " + site[0], site[1])
        by_site[(site[0] if os.environ.get("BYLINE") else site[0].rsplit(":",1)[0], site[1])] += sz
        f = site[0].rsplit(":", 1)[0]
        by_file[f] += sz
        by_crate[f.split("/")[0]] += sz
    MB = 1 << 20
    print(f"entries {len(entries)} sum {seen/MB:.1f} MB of total {total/MB:.1f} MB ({100*seen/total:.1f}%)")
    print("-- by crate"); [print(f"{v/MB:8.2f} MB {100*v/total:5.1f}%  {k}") for k, v in by_crate.most_common(25)]
    print("-- by file"); [print(f"{v/MB:8.2f} MB {100*v/total:5.1f}%  {k}") for k, v in by_file.most_common(40)]
    print("-- by site"); [print(f"{v/MB:8.2f} MB {100*v/total:5.1f}%  {k[0]}  {k[1]}") for k, v in by_site.most_common(top)]

main()
