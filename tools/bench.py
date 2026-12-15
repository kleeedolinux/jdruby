#!/usr/bin/env python3
"""Benchmark runner: wall time and peak RSS per implementation.

  tools/bench.py                          # ref (CRuby 4.0) and ref + YJIT
  tools/bench.py --impl jd=target/release/jdruby --runs 5 --filter micro

Each benchmark prints a checksum; outputs must agree across implementations
(the first implementation listed is the truth), otherwise the cell says WRONG.
"""
import argparse, json, os, shlex, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REF = os.path.expanduser("~/jdruby/ref/bin/ruby")


def once(cmd, path, timeout):
    t0 = time.time()
    try:
        p = subprocess.Popen(cmd + [path], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             stdin=subprocess.DEVNULL)
        try:
            out, err = p.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            p.kill()
            p.communicate()
            return None, "timeout", 0
    except OSError as e:
        return None, "error: %s" % e, 0
    dt = time.time() - t0
    if p.returncode != 0:
        return None, "exit %s: %s" % (p.returncode, err.decode("utf-8", "replace").strip()[-120:]), 0
    return dt, out, 0


def rss_kb(cmd, path, timeout):
    """Peak RSS of one run, via /usr/bin/time."""
    try:
        p = subprocess.run(["/usr/bin/time", "-f", "%M"] + cmd + [path], capture_output=True,
                           timeout=timeout, stdin=subprocess.DEVNULL)
        return int(p.stderr.decode().strip().split("\n")[-1])
    except Exception:
        return 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--impl", action="append", default=[], help="name=command")
    ap.add_argument("--no-defaults", action="store_true")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--timeout", type=float, default=120)
    ap.add_argument("--filter", default="")
    ap.add_argument("--json", default="")
    a = ap.parse_args()
    impls = [] if a.no_defaults else [("ref", [REF]), ("yjit", [REF, "--yjit"])]
    for s in a.impl:
        n, c = s.split("=", 1)
        impls.append((n, shlex.split(os.path.expanduser(c))))

    files = []
    for d, _, fs in os.walk(os.path.join(ROOT, "bench")):
        for f in sorted(fs):
            p = os.path.join(d, f)
            rel = os.path.relpath(p, ROOT).replace(os.sep, "/")
            # bench/gc/ programs print timings (not comparable output): skip
            # unless --filter explicitly selects them.
            if rel.startswith("bench/gc/") and "gc" not in a.filter:
                continue
            if f.endswith(".rb") and a.filter in p:
                files.append(p)
    files.sort()
    res = {}
    names = [n for n, _ in impls]
    print("%-26s" % "benchmark" + "".join("%12s %7s" % (n + " s", "MB") for n in names) + "   last/best-other")
    for path in files:
        rel = os.path.relpath(path, os.path.join(ROOT, "bench"))
        truth = None
        row = {}
        for n, cmd in impls:
            times, note = [], ""
            for _ in range(a.runs):
                dt, out, _ = once(cmd, path, a.timeout)
                if dt is None:
                    note = out
                    break
                if truth is None:
                    truth = out
                elif out != truth:
                    note = "WRONG"
                    break
                times.append(dt)
            if note:
                row[n] = {"error": note if isinstance(note, str) else "?"}
            else:
                times.sort()
                row[n] = {"min": times[0], "median": times[len(times) // 2],
                          "rss_mb": rss_kb(cmd, path, a.timeout) / 1024.0}
        res[rel] = row
        line = "%-26s" % rel
        for n in names:
            r = row[n]
            line += ("%12.3f %7.0f" % (r["min"], r["rss_mb"])) if "min" in r else "%20s" % r["error"][:19]
        last = row[names[-1]]
        others = [row[n]["min"] for n in names[:-1] if "min" in row[n]]
        if "min" in last and others:
            line += "   %.2fx" % (last["min"] / min(others))
        print(line, flush=True)
    if a.json:
        with open(a.json, "w") as f:
            json.dump(res, f, indent=1, sort_keys=True)


if __name__ == "__main__":
    main()
