#!/usr/bin/env python3
"""ruby/spec runner: one process per spec file, per-file timeout, -j parallelism.

  tools/rubyspec.py --impl ~/jdruby/ref/bin/ruby --out ref.json language core/true
  tools/rubyspec.py --impl 'jdruby -O0' --ref ref.json --out jd.json language core/true
  tools/rubyspec.py --report jd.json --ref ref.json          # table only
  tools/rubyspec.py ... --baseline old.json                  # exit 1 on regressions

Every file is classified as
  ok          summary printed, 0 failures, 0 errors
  failures    summary printed, some failures/errors
  load-error  no summary and normal exit before any example ran
  aborted     examples ran, then the process exited without a summary
  crash       killed by a signal / exit >= 126 / Rust panic / abort
  timeout     exceeded --timeout
Passed examples = examples - failures - errors (0 when there is no summary).
The total column is the reference's example count for the same file, so files
that cannot load count fully as missing. No tags are used: every spec runs.
"""
import argparse, collections, concurrent.futures as cf, json, os, re, shlex, shutil, signal, subprocess, sys, time

SUMMARY = re.compile(r"(\d+) files?, (\d+) examples?, (\d+) expectations?, (\d+) failures?, (\d+) errors?, (\d+) tagged")
HEAD = re.compile(r"^\d+\)\n(.*?) (FAILED|ERROR)\n(.*?)\n", re.M)


def find_files(spec, subsets):
    out = []
    for s in subsets:
        p = os.path.join(spec, s)
        if os.path.isfile(p):
            out.append(s)
            continue
        if not os.path.isdir(p):
            sys.exit("rubyspec: no such subset %s" % p)
        for d, dirs, fs in os.walk(p):
            dirs[:] = [x for x in dirs if x not in ("fixtures", "shared")]
            for f in fs:
                if f.endswith("_spec.rb"):
                    out.append(os.path.relpath(os.path.join(d, f), spec).replace(os.sep, "/"))
    if not out:
        sys.exit("rubyspec: no spec files found in %s" % subsets)
    return sorted(set(out))


def cause(msg):
    m = msg.strip()
    m = re.sub(r"0x[0-9a-f]+", "0x..", m)
    m = re.sub(r"#<([A-Z]\w*(::\w+)*)[^>]*>", r"#<\1>", m)
    return m[:140]


def run_one(impl, mspec_run, spec, rel, timeout, env=None):
    t0 = time.time()
    cmd = impl + [mspec_run, rel]
    # We invoke mspec-run directly. Provide the executable and flags its
    # normal launcher sets, including an empty flags string for CRuby.
    # Subprocess fixtures (e.g. Process.kill) consume these variables too.
    env = dict(os.environ if env is None else env,
               RUBY_EXE=shutil.which(impl[0]) or impl[0], RUBY_FLAGS=" ".join(impl[1:]))
    # own session so a timeout kills the whole process group (spec files fork and
    # spawn children; killing only the direct child left orphans running for hours)
    p = subprocess.Popen(cmd, cwd=spec, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                         stdin=subprocess.DEVNULL, env=env, start_new_session=True)
    try:
        out, err = p.communicate(timeout=timeout)
        rc = p.returncode
    except subprocess.TimeoutExpired:
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except OSError:
            pass
        try:
            out, err = p.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            out, err = b"", b""
        rc = "timeout"
    else:
        # reap stray children of a finished spec file too
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except OSError:
            pass
    dt = time.time() - t0
    o = out.decode("utf-8", "replace")
    e = err.decode("utf-8", "replace")
    r = {"secs": round(dt, 2), "rc": rc, "examples": 0, "failures": 0, "errors": 0, "passed": 0, "causes": []}
    m = None
    for m in SUMMARY.finditer(o):
        pass
    crashed = rc == "timeout" or (isinstance(rc, int) and (rc < 0 or rc >= 126)) or "panicked at" in e or "SIGSEGV" in e
    if m and not crashed:
        _, ex, _, fa, er, _ = map(int, m.groups())
        r.update(examples=ex, failures=fa, errors=er, passed=max(0, ex - fa - er))
        r["status"] = "ok" if fa + er == 0 else "failures"
        r["causes"] = [cause("%s: %s" % (k, msg)) for _, k, msg in HEAD.findall(o)]
    elif rc == "timeout":
        r["status"] = "timeout"
    elif crashed:
        r["status"] = "crash"
    elif re.search(r"^[.FE]+", o.split("\n", 1)[1] if "\n" in o else "", re.M):
        r["status"] = "aborted"  # examples started running, then the process exited
    else:
        r["status"] = "load-error"
    if r["status"] in ("crash", "timeout", "load-error", "aborted"):
        lines = [l for l in (e + "\n" + o).strip().split("\n")
                 if l.strip() and not l.startswith("jdruby 0") and not l.lstrip().startswith("from ")]
        prog = [l for l in lines if re.fullmatch(r"[.FE]+", l)]
        msg = [l for l in lines if l not in prog]
        r["why"] = " | ".join(msg[:2] + prog[-1:])[:300]
        if r["status"] in ("load-error", "aborted"):
            r["causes"] = [cause(r["status"].upper() + ": " + (msg[0] if msg else "no output"))]
    return rel, r


def table(res, ref, out=sys.stdout):
    dirs = collections.OrderedDict()
    for rel in sorted(res):
        parts = rel.split("/")
        d = parts[0] if parts[0] == "language" else "/".join(parts[:2])
        dirs.setdefault(d, []).append(rel)
    hdr = "%-22s %5s %8s %8s %6s %4s %5s %5s %5s %5s" % ("directory", "files", "passed", "refpass", "pct", "ok", "fail", "load", "abort", "crash/to")
    print(hdr, file=out)
    T = collections.Counter()
    for d, rels in dirs.items():
        c = collections.Counter()
        for rel in rels:
            r = res[rel]
            rr = ref.get(rel) if ref else None
            tot = rr["passed"] if rr else r["examples"]
            c["files"] += 1
            c["passed"] += min(r["passed"], tot) if rr else r["passed"]
            c["total"] += tot
            c[r["status"]] += 1
        print("%-22s %5d %8d %8d %5.1f%% %4d %5d %5d %5d %5d" % (d, c["files"], c["passed"], c["total"],
              100.0 * c["passed"] / max(1, c["total"]), c["ok"], c["failures"], c["load-error"],
              c["aborted"], c["crash"] + c["timeout"]), file=out)
        T.update(c)
    print("%-22s %5d %8d %8d %5.1f%% %4d %5d %5d %5d %5d" % ("TOTAL", T["files"], T["passed"], T["total"],
          100.0 * T["passed"] / max(1, T["total"]), T["ok"], T["failures"], T["load-error"],
          T["aborted"], T["crash"] + T["timeout"]), file=out)
    return T


def stress(a):
    """--stress: random sample under the GC stress/verify switches; crashes
    (signal, panic, abort, verify failure) are printed with file, tier and seed."""
    import random
    seed = a.seed or int(time.time())
    impl = shlex.split(a.impl)
    if "/" in impl[0]:
        impl[0] = os.path.abspath(os.path.expanduser(impl[0]))
    spec = os.path.abspath(a.spec)
    mspec_run = os.path.join(os.path.abspath(a.mspec), "bin", "mspec-run")
    files = find_files(spec, a.subsets)
    rnd = random.Random(seed)
    pick = sorted(rnd.sample(files, max(1, int(len(files) * a.stress / 100.0))))
    print("stress: seed %d, %d of %d files, tiers %s" % (seed, len(pick), len(files), a.tiers), flush=True)
    bad = []
    for tier in a.tiers.split(","):
        env = dict(os.environ, JDRUBY_GC_STRESS="1", JDRUBY_GC_VERIFY="1", JDRUBY_TIER=tier)
        with cf.ThreadPoolExecutor(a.jobs) as ex:
            futs = [ex.submit(run_one, impl, mspec_run, spec, f, a.timeout, env) for f in pick]
            for fu in cf.as_completed(futs):
                rel, r = fu.result()
                if r["status"] in ("crash", "aborted"):
                    bad.append((rel, tier, r["status"], r.get("why", "")))
                    print("  CRASH tier %s seed %d %s: %s %s" % (tier, seed, rel, r["status"], r.get("why", "")), flush=True)
    print("stress: %d crashes (seed %d)" % (len(bad), seed))
    return 1 if bad else 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("subsets", nargs="*")
    ap.add_argument("--impl", default=os.path.expanduser("~/jdruby/ref/bin/ruby"))
    ap.add_argument("--spec", default=os.path.expanduser("~/jdruby/ext/spec"))
    ap.add_argument("--mspec", default=os.path.expanduser("~/jdruby/ext/mspec"))
    ap.add_argument("--timeout", type=float, default=120)
    ap.add_argument("-j", "--jobs", type=int, default=8)
    ap.add_argument("--out", default="")
    ap.add_argument("--ref", default="", help="reference JSON: totals come from it")
    ap.add_argument("--baseline", default="", help="earlier JSON of this impl: report regressions")
    ap.add_argument("--report", default="", help="print table of an existing JSON, run nothing")
    ap.add_argument("--causes", type=int, default=25)
    ap.add_argument("--list", action="store_true", help="list non-ok files")
    ap.add_argument("--rank", type=int, default=0, help="with --ref: list the N files missing most examples")
    ap.add_argument("--stress", type=float, default=0,
                    help="GC stress round: rerun this percentage of the files (random, --seed) under "
                         "JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 in each --tiers tier; report crashes only")
    ap.add_argument("--seed", type=int, default=0, help="--stress file sample seed (0 = time)")
    ap.add_argument("--tiers", default="0,1", help="--stress tiers (JDRUBY_TIER values)")
    a = ap.parse_args()
    a.jobs = min(a.jobs, 12)
    ref = json.load(open(a.ref))["files"] if a.ref else None
    if a.stress:
        sys.exit(stress(a))

    if a.report:
        res = json.load(open(a.report))["files"]
    else:
        if not a.subsets:
            sys.exit("rubyspec: give subsets, e.g. language core/array")
        impl = shlex.split(a.impl)
        if "/" in impl[0]:
            impl[0] = os.path.abspath(os.path.expanduser(impl[0]))
        spec = os.path.abspath(a.spec)
        mspec_run = os.path.join(os.path.abspath(a.mspec), "bin", "mspec-run")
        files = find_files(spec, a.subsets)
        res = {}
        t0 = time.time()
        with cf.ThreadPoolExecutor(a.jobs) as ex:
            futs = [ex.submit(run_one, impl, mspec_run, spec, f, a.timeout) for f in files]
            for i, fu in enumerate(cf.as_completed(futs)):
                rel, r = fu.result()
                res[rel] = r
                if r["status"] in ("crash", "timeout"):
                    print("  %s %s %s" % (r["status"], rel, r.get("why", "")), flush=True)
                if (i + 1) % 50 == 0:
                    print("  [%d/%d] %.0fs" % (i + 1, len(files), time.time() - t0), flush=True)
        if a.out:
            json.dump({"impl": a.impl, "subsets": a.subsets, "date": time.strftime("%Y-%m-%d %H:%M"),
                       "files": res}, open(a.out, "w"), indent=1, sort_keys=True)

    table(res, ref)
    cc = collections.Counter(c for r in res.values() for c in r.get("causes", []))
    if a.causes:
        print("\ntop causes (failing examples):")
        for c, n in cc.most_common(a.causes):
            print("%5d  %s" % (n, c))
    bad = sorted((r["status"], k, r.get("why", "")) for k, r in res.items() if r["status"] in ("crash", "timeout"))
    if bad:
        print("\ncrash/timeout:")
        for s, k, w in bad:
            print("  %-8s %s  %s" % (s, k, w))
    if a.list:
        print("\nload errors:")
        for k in sorted(res):
            if res[k]["status"] in ("load-error", "aborted"):
                print("  %s  %s" % (k, res[k].get("why", "")))
    if a.rank and ref:
        miss = sorted(((ref[k]["passed"] - min(res[k]["passed"], ref[k]["passed"]), k) for k in res if k in ref),
                      reverse=True)
        print("\nfiles by missing examples (top %d):" % a.rank)
        for n, k in miss[:a.rank]:
            if n <= 0:
                break
            cs = collections.Counter(res[k].get("causes", [])).most_common(1)
            print("%5d  %-55s %s" % (n, k, cs[0][0][:70] if cs else res[k]["status"]))
    code = 0
    if a.baseline:
        base = json.load(open(a.baseline))["files"]
        reg = sorted(k for k in base if k in res and res[k]["passed"] < base[k]["passed"])
        if reg:
            print("\nREGRESSIONS (%d):" % len(reg))
            for k in reg:
                print("  %s %d -> %d" % (k, base[k]["passed"], res[k]["passed"]))
            code = 1
    sys.exit(code)


if __name__ == "__main__":
    main()
