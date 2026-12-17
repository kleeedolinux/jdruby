#!/usr/bin/env python3
# compat11: list every spec file with a gap against CRuby, with its failure causes.
#   python3 tools/compat11_causes.py <jd.json> <ref.json> [prefix]
import json, sys
jd = json.load(open(sys.argv[1]))["files"]
rf = json.load(open(sys.argv[2]))["files"]
pre = sys.argv[3] if len(sys.argv) > 3 else ""
for f in sorted(jd):
    if not f.startswith(pre):
        continue
    e, r = jd[f], rf.get(f, {})
    gap = r.get("passed", 0) - e.get("passed", 0)
    if gap <= 0:
        continue
    print("%3d %s [%s]" % (gap, f, e.get("status")))
    for c in e.get("causes", [])[:8]:
        print("      " + c[:150])
