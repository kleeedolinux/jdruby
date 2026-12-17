#!/usr/bin/env python3
# compat10: ruby/spec gap histogram per spec directory.
#   python3 tools/compat10_hist.py <jd.json> <ref.json> [N] [depth]
# gap = CRuby passed - JDRuby passed (covers failures, errors, crashes, timeouts).
import json, sys, collections
jd = json.load(open(sys.argv[1]))["files"]
rf = json.load(open(sys.argv[2]))["files"]
n = int(sys.argv[3]) if len(sys.argv) > 3 else 25
depth = int(sys.argv[4]) if len(sys.argv) > 4 else 2
g = collections.Counter(); fe = collections.Counter(); cfe = collections.Counter(); st = collections.defaultdict(set)
tj = tr = 0
for f, e in jd.items():
    r = rf.get(f, {})
    d = "/".join(f.split("/")[:depth])
    if f.startswith("language/"): d = f.rsplit("_spec", 1)[0]
    jp, rp = e.get("passed", 0), r.get("passed", 0)
    tj += jp; tr += rp
    if rp > jp:
        g[d] += rp - jp
        fe[d] += e.get("failures", 0) + e.get("errors", 0)
        cfe[d] += r.get("failures", 0) + r.get("errors", 0)
        if e.get("status") != "ok": st[d].add(e.get("status"))
print("TOTAL jd passed %d  cruby passed %d" % (tj, tr))
for d, v in g.most_common(n):
    print("%-40s gap %4d  jd F+E %4d  cr F+E %4d %s" % (d, v, fe[d], cfe[d], ",".join(sorted(map(str, st[d])))))
