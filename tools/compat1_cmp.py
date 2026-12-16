"""compat1: compare passed counts of the files in NEW.json against OLD.json (same files)."""
import json, sys
old = json.load(open(sys.argv[1]))["files"]
new = json.load(open(sys.argv[2]))["files"]
to, tn = 0, 0
for f, x in sorted(new.items()):
    o = (old.get(f) or {}).get("passed", 0)
    n = x.get("passed", 0)
    to += o
    tn += n
    if o != n:
        print(f"{f}: {o} -> {n}")
print(f"total {to} -> {tn}")
