"""compat2: group ruby/spec failures by normalised cause.
usage: python3 compat2_causes.py RUN.json REF.json [top]
Timeouts/crashes/load errors count every missing example of the file as one cause."""
import json, re, sys
from collections import Counter, defaultdict

run = json.load(open(sys.argv[1]))["files"]
ref = json.load(open(sys.argv[2]))["files"]
top = int(sys.argv[3]) if len(sys.argv) > 3 else 30


def norm(c):
    c = re.sub(r"0x[0-9a-f]+", "0x?", c)
    c = re.sub(r"#<(\w[\w:]*)[^>]*>", r"#<\1>", c)
    c = re.sub(r'"[^"]*"', '"?"', c)
    c = re.sub(r"'[^']*'", "'?'", c)
    c = re.sub(r"\b\d+(\.\d+)?\b", "N", c)
    c = re.sub(r"(undefined method )\S+", r"\1M", c) if False else c
    return c[:110]


cnt = Counter()
files = defaultdict(set)
dirs = defaultdict(Counter)
for f, x in run.items():
    rp = (ref.get(f) or {}).get("passed", 0) if isinstance(ref.get(f), dict) else 0
    jp = x.get("passed", 0) if isinstance(x, dict) else 0
    miss = max(rp - jp, 0)
    if miss == 0:
        continue
    st = x.get("status") if isinstance(x, dict) else "?"
    d = "/".join(f.split("/")[:2])
    if st not in ("ok", "fail", "failures"):
        k = "FILE " + str(st)
        cnt[k] += miss
        files[k].add(f)
        dirs[d][k] += miss
        continue
    cs = x.get("causes") or []
    if not cs:
        k = "(no cause recorded)"
        cnt[k] += miss
        files[k].add(f)
        dirs[d][k] += miss
        continue
    share = miss / len(cs)
    for c in cs:
        k = norm(c)
        cnt[k] += share
        files[k].add(f)
        dirs[d][k] += share
print("total missing", round(sum(cnt.values())))
for k, n in cnt.most_common(top):
    fl = sorted(files[k])
    print(f"{n:7.1f} {len(fl):4d}f  {k}  [{', '.join(fl[:3])}]")
if "-d" in sys.argv:
    for d, c in sorted(dirs.items(), key=lambda t: -sum(t[1].values()))[:40]:
        print(f"{sum(c.values()):7.1f} {d}: " + "; ".join(f"{k} {v:.0f}" for k, v in c.most_common(3)))
