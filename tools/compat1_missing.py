import json, sys
a = json.load(open(sys.argv[1]))["files"]
r = json.load(open(sys.argv[2]))["files"]
k0 = next(iter(a))
if len(sys.argv) > 3:
    print(k0, a[k0], r.get(k0))
rows = []
for f, x in a.items():
    rx = r.get(f) or {}
    def p(d):
        if not isinstance(d, dict):
            return 0
        if False:
            return 0
        return d.get("passed", 0)
    rp = p(rx)
    jp = min(p(x), rp)
    if rp - jp > 0:
        rows.append((rp - jp, f, x.get("status")))
rows.sort(reverse=True)
for m, f, s in rows[: int(sys.argv[4]) if len(sys.argv) > 4 else 60]:
    print(m, f, s)
print("total missing", sum(m for m, _, _ in rows))
