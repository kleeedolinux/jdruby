#!/usr/bin/env python3
"""yj3: self-time attribution of a perf profile with JIT names.
  python3 yj3_attr.py jd|cruby PERF.data REQS [top] [mapfile]
Runs `perf script` itself (leaf frame of each sample), resolves addresses in
anonymous / memfd code through /tmp/perf-<pid>.map (JDRUBY_PERFMAP=1 or
ruby --yjit-perf), groups symbols with bench/rails/buckets.py rules plus a few
finer jd buckets, and prints ms per request per bucket and the top symbols."""
import bisect, collections, os, re, subprocess, sys

class buckets:  # the rule tables of bench/rails/buckets.py (it runs main() on import)
    _src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "rails", "buckets.py")).read()
    _ns = {}
    exec(_src.split("def main")[0], _ns)
    JD, CR = _ns["JD"], _ns["CR"]

EXTRA_JD = [
    ("jit: tier-2 code (named)", r"\bt2:|^perf-\S+ \S+ (jd_|_jd|f\d)"),
    ("jit: baseline code (named)", r"\bbl:"),
    ("blocks/procs/instance_exec/define_method", r"instance_exec|instance_eval|class_exec|define_method|bmethod|yield|call_block|proc::|Proc|invoke_block|block_call"),
    ("method_missing/respond_to?", r"method_missing|respond_to"),
    ("tier transitions (tramp/enter/osr/deopt)", r"tramp|::enter|osr|deopt|bbv_exit|side_exit|promote"),
    ("compile-server traffic", r"compile_server|cserver|oop_|ser::"),
    ("locks/GVL", r"futex|pthread_mutex|Mutex|gvl|sched::"),
    ("core: String", r"jdruby_core::string"),
    ("core: Hash", r"jdruby_core::hash|jdruby_runtime::hash"),
    ("core: Array", r"jdruby_core::array"),
    ("core: Symbol", r"jdruby_core::symbol"),
    ("core: Regexp", r"jdruby_core::regexp|onig"),
    ("core: Time", r"jdruby_core::time"),
    ("core: IO", r"jdruby_core::(io|file|sys)"),
    ("alloc fast/slow", r"alloc|new_obj|newobj"),
]


def load_map(paths):
    ents = []
    for p in paths:
        try:
            for l in open(p, errors="replace"):
                f = l.rstrip("\n").split(" ", 2)
                if len(f) == 3:
                    ents.append((int(f[0], 16), int(f[1], 16), f[2]))
        except OSError:
            pass
    ents.sort()
    return ents, [e[0] for e in ents]


def main():
    impl, data, reqs = sys.argv[1], sys.argv[2], float(sys.argv[3])
    top = int(sys.argv[4]) if len(sys.argv) > 4 else 40
    maps = sys.argv[5:]
    ents, starts = load_map(maps)
    out = subprocess.run(["perf", "script", "--no-inline", "-i", data, "-F", "ip,sym,dso", "-G"], capture_output=True, text=True, errors="replace").stdout
    cnt = collections.Counter()
    n = 0
    pending = None
    for l in out.splitlines():
        s = l.strip()
        if not s:
            continue
        m = re.search(r"(?:^|\s)([0-9a-f]{4,})\s+(.*?)\s*\(([^()]*)\)$", s)
        if not m:
            continue
        ip = int(m.group(1), 16)
        sym, dso = m.group(2), m.group(3)
        sym = re.sub(r"\+0x[0-9a-f]+$", "", sym)
        if sym in ("[unknown]", "") or "memfd" in dso or "anon" in dso or dso == "[unknown]":
            i = bisect.bisect_right(starts, ip) - 1
            if i >= 0 and ip < ents[i][0] + ents[i][1]:
                sym, dso = ents[i][2], "perf-map"
        cnt[(dso.rsplit("/", 1)[-1], sym)] += 1
        n += 1
    rules = [(nm, re.compile(r)) for nm, r in ((EXTRA_JD if impl == "jd" else []) + (buckets.JD if impl == "jd" else buckets.CR))]
    agg = collections.Counter()
    rows = []
    for (dso, sym), c in cnt.items():
        key = f"{dso} [.] {sym}"
        b = next((nm for nm, r in rules if r.search(key)), "unattributed")
        agg[b] += c
        rows.append((c, dso, sym, b))
    # perf -F 999 on one CPU-bound thread: each sample ~1 ms of CPU
    hz = float(os.environ.get("HZ", "999"))
    ms = lambda c: 1000.0 * c / hz / reqs
    print(f"{impl}: {n} samples, {reqs:.0f} requests, {ms(n):.2f} ms CPU per request (sampled)")
    for b, c in agg.most_common():
        print(f"  {ms(c):6.2f} ms  {100 * c / n:5.1f}%  {b}")
    print(f"top {top} symbols")
    for c, d, s, b in sorted(rows, reverse=True)[:top]:
        print(f"  {100 * c / n:5.2f}% {ms(c):5.2f}ms  {s[:110]}  [{d}] <{b}>")


main()
