#!/usr/bin/env python3
"""cg11: best-of-N wall and CPU time (ms) of a Ruby file under env settings.

    tm.py <runs> <file.rb> [setting ...]
setting: "base", "yjit" (reference ruby --yjit) or "A=1,B=2" env overrides
(BIN=<path> in a setting runs that binary instead).
CPU = user+sys of the child (all threads), less sensitive to box load.
Binary: $B or $CARGO_TARGET_DIR/release/jdruby. Settings are interleaved.
"""
import os, resource, subprocess, sys, time

n, f = int(sys.argv[1]), sys.argv[2]
sets = sys.argv[3:] or ["base"]
B = os.environ.get("B") or os.path.join(os.environ["CARGO_TARGET_DIR"], "release/jdruby")
REF = os.path.expanduser("~/jdruby/ref/bin/ruby")
best = {s: [1e9, 1e9] for s in sets}
for _ in range(n):
    for s in sets:
        env = dict(os.environ)
        cmd = [B, f]
        if s == "yjit":
            cmd = [REF, "--yjit", f]
        elif s != "base":
            for kv in s.split(","):
                k, v = kv.split("=", 1)
                if k == "BIN":  # cg17: A/B of two binaries, e.g. BIN=/path/ref
                    cmd = [v, f]
                else:
                    env[k] = v
        r0 = resource.getrusage(resource.RUSAGE_CHILDREN)
        t0 = time.perf_counter()
        subprocess.run(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        w = (time.perf_counter() - t0) * 1e3
        r1 = resource.getrusage(resource.RUSAGE_CHILDREN)
        c = (r1.ru_utime - r0.ru_utime + r1.ru_stime - r0.ru_stime) * 1e3
        best[s][0] = min(best[s][0], w)
        best[s][1] = min(best[s][1], c)
print(os.getloadavg())
for s in sets:
    print(f"{s:50s} wall {best[s][0]:7.1f} ms  cpu {best[s][1]:7.1f} ms")
