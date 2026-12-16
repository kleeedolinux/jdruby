#!/usr/bin/env python3
"""cg18: AOT executable vs JIT binary vs CRuby (box).

    aotmeasure.py <jdruby> [runs]     (from the repo root)
Per script: executable size, best-of-N wall ms, lowest peak RSS (MB) over the
runs (wait4 ru_maxrss), whether libLLVM got mapped (AOT: JDRUBY_STATS line is
not available, so /proc maps are sampled at exit through an LD-free probe:
the AOT run uses JDRUBY_MEM_STATS=1 whose line reports llvm_loaded).
Implementations are interleaved run by run.
"""
import os, subprocess, sys, tempfile, time

B = sys.argv[1]
N = int(sys.argv[2]) if len(sys.argv) > 2 else 5
REF = os.path.expanduser("~/jdruby/ref/bin/ruby")
T = tempfile.mkdtemp()
scripts = [("e1", None), ("fib", "bench/micro/fib.rb"), ("binary_trees", "bench/kernels/binary_trees.rb"),
           ("string_build", "bench/micro/string_build.rb"), ("http_app", "tests/aot/http_app.rb")]
print("%-13s %-5s %8s %9s %8s %s" % ("script", "impl", "size_MB", "wall_ms", "rss_MB", "llvm"))


def run(cmd, env=None):
    t0 = time.perf_counter()
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, env=env)
    err = p.stderr.read()
    _, st, ru = os.wait4(p.pid, 0)
    return (time.perf_counter() - t0) * 1e3, ru.ru_maxrss / 1024.0, err.decode(errors="replace")


for name, f in scripts:
    if f is None:
        f = os.path.join(T, "e1.rb")
        open(f, "w").write("p 1\n")
    exe = os.path.join(T, name + ".aot")
    b = subprocess.run([B, "build", f, "-o", exe, "--strip"], capture_output=True)
    if b.returncode != 0:
        print(name, "build failed", b.stderr.decode()[:300])
        continue
    impls = {"aot": [exe], "jit": [B, f], "ruby": [REF, f]}
    best = {k: [1e9, 1e9, ""] for k in impls}
    for _ in range(N):
        for k, cmd in impls.items():
            env = dict(os.environ)
            if k != "ruby":
                env["JDRUBY_MEM_STATS"] = "1"
            w, r, err = run(cmd, env)
            best[k][0] = min(best[k][0], w)
            best[k][1] = min(best[k][1], r)
            if "llvm_loaded=" in err:
                best[k][2] = err.split("llvm_loaded=")[1].split()[0]
    for k, cmd in impls.items():
        sz = os.path.getsize(cmd[0]) / 1048576.0
        print("%-13s %-5s %8.1f %9.1f %8.1f %s" % (name, k, sz, best[k][0], best[k][1], best[k][2]))
    sys.stdout.flush()
