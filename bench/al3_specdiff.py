#!/usr/bin/env python3
# al3: per-file differences between two tools/rubyspec.py --out JSON files
import json, sys
a, b = (json.load(open(p)) for p in sys.argv[1:3])
def files(d):
    if isinstance(d, dict) and "files" in d:
        d = d["files"]
    if isinstance(d, list):
        return {x.get("file") or x.get("path") or str(i): x for i, x in enumerate(d)}
    return d
fa, fb = files(a), files(b)
n = 0
for k in sorted(set(fa) | set(fb)):
    x, y = fa.get(k), fb.get(k)
    strip = lambda d: {k: v for k, v in d.items() if k != "secs"} if isinstance(d, dict) else d
    x, y = strip(x), strip(y)
    sx = json.dumps(x, sort_keys=True) if x is not None else None
    sy = json.dumps(y, sort_keys=True) if y is not None else None
    if sx != sy:
        n += 1
        if n <= 20:
            print("DIFF", k, (sx or "")[:200], "|", (sy or "")[:200])
print("files", len(fa), len(fb), "differing", n)
