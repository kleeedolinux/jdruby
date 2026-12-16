"""compat6: per-file passed-count differences between two ruby/spec runs.
usage: python3 compat6_specdiff.py OLD.json NEW.json [top]"""
import json, sys

old = json.load(open(sys.argv[1]))["files"]
new = json.load(open(sys.argv[2]))["files"]
top = int(sys.argv[3]) if len(sys.argv) > 3 else 40
def p(x):
    return x.get("passed", 0) if isinstance(x, dict) else 0
rows = []
for f in set(old) | set(new):
    a, b = p(old.get(f)), p(new.get(f))
    if a != b:
        st = new.get(f, {}).get("status") if isinstance(new.get(f), dict) else "?"
        rows.append((b - a, f, a, b, st))
rows.sort()
print("net", sum(r[0] for r in rows), "lost", sum(r[0] for r in rows if r[0] < 0), "gained", sum(r[0] for r in rows if r[0] > 0))
for r in rows[:top]:
    print("%5d %-62s %4d -> %4d %s" % r)
print("...")
for r in rows[-top // 2:]:
    print("%5d %-62s %4d -> %4d %s" % r)
