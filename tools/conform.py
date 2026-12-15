#!/usr/bin/env python3
"""Differential conformance runner.

Runs every tests/lang/**/*.rb under the reference Ruby and under a candidate,
and compares stdout + exit status (stderr only when --stderr is given, after
normalising paths). Expected output is never stored: it always comes from the
reference interpreter.

  tools/conform.py --impl target/release/jdruby
  tools/conform.py --impl ruby            # reference vs the system Ruby 3.2
  tools/conform.py --baseline tests/baseline.json [--update-baseline]
"""
import argparse, concurrent.futures as cf, json, os, re, shlex, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def run(cmd, path, timeout):
    t0 = time.time()
    try:
        p = subprocess.run(cmd + [path], capture_output=True, timeout=timeout,
                           cwd=os.path.dirname(path), stdin=subprocess.DEVNULL)
        return p.returncode, p.stdout, p.stderr, time.time() - t0
    except subprocess.TimeoutExpired as e:
        return "timeout", e.stdout or b"", e.stderr or b"", time.time() - t0
    except OSError as e:
        return "crash", b"", str(e).encode(), 0.0


def norm_err(b, path):
    s = b.decode("utf-8", "replace").replace(path, "FILE").replace(os.path.basename(path), "FILE")
    return re.sub(r"0x[0-9a-f]{6,}", "0xXX", s)


def first_diff(a, b):
    al, bl = a.decode("utf-8", "replace").split("\n"), b.decode("utf-8", "replace").split("\n")
    for i in range(max(len(al), len(bl))):
        x = al[i] if i < len(al) else "<eof>"
        y = bl[i] if i < len(bl) else "<eof>"
        if x != y:
            return "line %d: expected %r, got %r" % (i + 1, x[:160], y[:160])
    return "identical"


def check(path, ref, impl, timeout, stderr):
    rc, out, err, _ = run(ref, path, timeout)
    if not isinstance(rc, int):
        return "badref", "reference %s" % rc, 0.0
    c_rc, c_out, c_err, dt = run(impl, path, timeout)
    if c_rc == "timeout":
        return "timeout", "", dt
    if c_rc == "crash" or (isinstance(c_rc, int) and (c_rc < 0 or c_rc >= 126)):
        tail = c_err.decode("utf-8", "replace").strip().split("\n")[-1][:200]
        return "crash", "status %s: %s" % (c_rc, tail), dt
    # object addresses (#<Proc:0x...>, #<Object:0x...>) differ between any two processes
    addr = lambda b: re.sub(rb"0x[0-9a-f]{6,}", b"0xXX", b)
    if addr(c_out) != addr(out):
        why = first_diff(out, c_out)
        if b"unsupported" in c_err:
            why += " | " + c_err.decode("utf-8", "replace").strip().split("\n")[0][:160]
        return "fail", why, dt
    if c_rc != rc:
        return "fail", "exit status: expected %s, got %s" % (rc, c_rc), dt
    if stderr and norm_err(err, path) != norm_err(c_err, path):
        return "fail", "stderr: " + first_diff(norm_err(err, path).encode(), norm_err(c_err, path).encode()), dt
    return "pass", "", dt


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--ref", default=os.path.expanduser("~/jdruby/ref/bin/ruby"))
    ap.add_argument("--impl", default=os.path.join(
        os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target")), "release", "jdruby"))
    ap.add_argument("--dir", default=os.path.join(ROOT, "tests", "lang"))
    ap.add_argument("--filter", default="")
    ap.add_argument("--timeout", type=float, default=20)
    ap.add_argument("--jobs", type=int, default=12)
    ap.add_argument("--stderr", action="store_true")
    ap.add_argument("--json", default="")
    ap.add_argument("--baseline", default="")
    ap.add_argument("--update-baseline", action="store_true")
    ap.add_argument("--quiet", action="store_true")
    a = ap.parse_args()
    ref, impl = shlex.split(a.ref), shlex.split(a.impl)
    # cwd changes per file, so every path given on the command line must be absolute
    a.dir = os.path.abspath(a.dir)
    for cmd in (ref, impl):
        if os.sep in cmd[0] or "/" in cmd[0]:
            cmd[0] = os.path.abspath(os.path.expanduser(cmd[0]))
    if a.baseline:
        a.baseline = os.path.abspath(a.baseline)
    if a.json:
        a.json = os.path.abspath(a.json)
    if not os.path.isdir(a.dir):
        sys.exit("conform: --dir %s is not a directory" % a.dir)

    files = []
    for d, _, fs in os.walk(a.dir):
        for f in fs:
            if f.endswith(".rb") and not f.startswith("_"):
                p = os.path.join(d, f)
                if a.filter in p:
                    files.append(p)
    files.sort()
    if not files:
        sys.exit("conform: no test files found under %s (filter %r)" % (a.dir, a.filter))
    results = {}
    with cf.ThreadPoolExecutor(a.jobs) as ex:
        futs = {ex.submit(check, p, ref, impl, a.timeout, a.stderr): p for p in files}
        for fu in cf.as_completed(futs):
            results[os.path.relpath(futs[fu], a.dir).replace(os.sep, "/")] = fu.result()

    kinds = ["pass", "fail", "crash", "timeout", "badref"]
    table = {}
    for rel, (st, _, _) in results.items():
        table.setdefault(rel.split("/")[0], dict.fromkeys(kinds, 0))[st] += 1
    print("%-28s %5s %5s %5s %7s %6s" % ("directory", *kinds))
    tot = dict.fromkeys(kinds, 0)
    for d in sorted(table):
        print("%-28s %5d %5d %5d %7d %6d" % (d, *[table[d][k] for k in kinds]))
        for k in kinds:
            tot[k] += table[d][k]
    n = max(1, len(results))
    print("%-28s %5d %5d %5d %7d %6d   %.1f%% pass of %d" %
          ("TOTAL", *[tot[k] for k in kinds], 100.0 * tot["pass"] / n, len(results)))
    if not a.quiet:
        for rel in sorted(results):
            st, why, _ = results[rel]
            if st != "pass":
                print("  %-7s %s  %s" % (st, rel, why))
    if a.json:
        with open(a.json, "w") as f:
            json.dump({"total": tot, "tests": {k: {"status": v[0], "why": v[1], "secs": round(v[2], 3)}
                                               for k, v in results.items()}}, f, indent=1, sort_keys=True)
    code = 0
    if a.baseline and os.path.exists(a.baseline) and not a.update_baseline:
        base = json.load(open(a.baseline))
        regress = sorted(t for t in base.get("passing", []) if t in results and results[t][0] != "pass")
        if regress:
            print("REGRESSIONS (%d):" % len(regress))
            for t in regress:
                print("  " + t)
            code = 1
    if a.baseline and a.update_baseline:
        with open(a.baseline, "w") as f:
            json.dump({"passing": sorted(t for t, r in results.items() if r[0] == "pass")}, f, indent=1)
    if tot["badref"]:
        print("ERROR: reference could not run %d file(s)" % tot["badref"])
        code = 2
    sys.exit(code)


if __name__ == "__main__":
    main()
