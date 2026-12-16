"""compat5: ruby/spec files with the most missing examples (ref passed - run passed).
usage: python3 compat5_missing.py RUN.json REF.json [prefix] [top]"""
import json, sys

run = json.load(open(sys.argv[1]))["files"]
ref = json.load(open(sys.argv[2]))["files"]
pre = sys.argv[3] if len(sys.argv) > 3 else ""
top = int(sys.argv[4]) if len(sys.argv) > 4 else 40
rows = []
for f, r in ref.items():
    if not f.startswith(pre) or not isinstance(r, dict):
        continue
    x = run.get(f) or {}
    rp, jp = r.get("passed", 0), (x.get("passed", 0) if isinstance(x, dict) else 0)
    if rp > jp:
        rows.append((rp - jp, f, x.get("status") if isinstance(x, dict) else "?"))
rows.sort(reverse=True)
print("total missing", sum(r[0] for r in rows), "in", len(rows), "files")
for m, f, st in rows[:top]:
    print("%4d %-60s %s" % (m, f, st))
