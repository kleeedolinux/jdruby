#!/usr/bin/env python3
"""mem1: attribute RSS of a JDRuby run. Usage: mem1_smaps.py <bin> <script.rb> [env=val...]
Runs the script, then dumps /proc/self/smaps from inside Ruby at exit, and
groups Rss / Private_Clean / Private_Dirty / Shared by mapping."""
import os, subprocess, sys, tempfile, collections

b, script = sys.argv[1], sys.argv[2]
env = dict(os.environ)
for kv in sys.argv[3:]:
    k, v = kv.split("=", 1)
    env[k] = v
out = tempfile.mktemp(prefix="mem1_smaps_")
wrap = tempfile.mktemp(prefix="mem1_wrap_", suffix=".rb")
with open(wrap, "w") as f:
    f.write("at_exit { File.write(%r, File.read('/proc/self/smaps') + \"\\nSTATUS\\n\" + File.read('/proc/self/status')) }\n" % out)
    f.write("load %r\n" % os.path.abspath(script))
subprocess.run([b, wrap], env=env, stdout=subprocess.DEVNULL, check=False)
txt = open(out).read()
smaps, status = txt.split("\nSTATUS\n")
agg = collections.defaultdict(lambda: collections.Counter())
cur = None
for l in smaps.splitlines():
    w = l.split()
    if not w:
        continue
    if "-" in w[0] and len(w) >= 5 and not w[0].endswith(":"):
        name = w[5] if len(w) > 5 else "[anon]"
        perm = w[1]
        if "libLLVM" in name:
            name = "libLLVM " + perm
        elif name.startswith("/") and ("jdruby" in name.split("/")[-1]):
            name = "exe " + perm
        elif name.startswith("/"):
            name = "lib:" + name.split("/")[-1].split(".so")[0]
        elif name == "[anon]" and perm == "r-xp":
            name = "[anon r-x (jit code)]"
        cur = name
        agg[cur]["n"] += 1
    elif w[0] in ("Rss:", "Private_Clean:", "Private_Dirty:", "Shared_Clean:", "Shared_Dirty:") and cur:
        agg[cur][w[0][:-1]] += int(w[1])
tot = collections.Counter()
rows = sorted(agg.items(), key=lambda kv: -kv[1]["Rss"])
print("%-34s %4s %8s %8s %8s %8s" % ("mapping", "n", "Rss", "PrivCln", "PrivDty", "Shared"))
for k, c in rows:
    for f in ("Rss", "Private_Clean", "Private_Dirty"):
        tot[f] += c[f]
    if c["Rss"] < 200:
        continue
    print("%-34s %4d %8.1f %8.1f %8.1f %8.1f" % (k, c["n"], c["Rss"] / 1024, c["Private_Clean"] / 1024, c["Private_Dirty"] / 1024, (c["Shared_Clean"] + c["Shared_Dirty"]) / 1024))
print("%-34s %4s %8.1f %8.1f %8.1f" % ("TOTAL", "", tot["Rss"] / 1024, tot["Private_Clean"] / 1024, tot["Private_Dirty"] / 1024))
for l in status.splitlines():
    if l.startswith(("VmHWM", "VmRSS", "RssAnon", "RssFile")):
        print(l)
os.unlink(out); os.unlink(wrap)
