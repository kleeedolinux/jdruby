#!/usr/bin/env python3
"""cpx: inclusive attribution of `perf script -F comm,tid,ip,sym,dso` samples
(frame-pointer call graphs) for the Ruby server thread.
  python3 bench/cpx_incl.py <comm-regex> <mode> [top] < script.txt
modes:
  entry   runtime function called directly by JIT/interp code (first physical
          frame below the innermost Ruby-code frame), inclusive, split by tier
  work    same, but looking through call plumbing (tramps, invoke, dispatch,
          send) to the function that does the work
  alloc   Rust-heap allocator samples (mimalloc/libc malloc family) by the
          nearest physical non-allocator function, and by its `work` entry
  leaf:<regex>  samples whose leaf symbol matches: nearest physical function
          outside the match, and its `work` entry
  self    self time by physical function of the leaf (inlined frames folded)
"""
import re, sys
from collections import Counter

comm_re = re.compile(sys.argv[1]); mode = sys.argv[2]
top = int(sys.argv[3]) if len(sys.argv) > 3 else 40
T2 = re.compile(r"^t2:|\[jd\d+_f")
T1 = re.compile(r"memfd:jdruby-baseline|jdruby_interp::baseline::bl_op")
T0 = re.compile(r"jdruby_interp::(exec|gen)\b")
PLUMB = re.compile(
    r"builtin_fast_tramp|builtin_tramp|call::invoke\b|call::dispatch\b|send_flags|jd_rt_send|jd_rt_super|super_call|vm::in_rust|vm::in_compiled|"
    r"call_proc|yield_|yield1|jd_rt_yield|jdruby_interp::(tramp|enter|run_code|run_n|send|enter_once|lazy_code_hook)|call::call\b|call_blk|call_kw|"
    r"call_public|new_instance|jd_rt_op_send|attr_reader_tramp|attr_writer_tramp|with_block|call::iterate|closure_proc_call|ops::function::|"
    r"core::ops|\{closure"
)
ALLOC = re.compile(
    r"\bmi_|_mi_|^malloc|^calloc|^realloc|^free$|^cfree|_int_malloc|_int_free|__rdl_|__rust_|__rustc|RawVec|alloc::alloc|exchange_malloc|"
    r"unlink_chunk|malloc_consolidate|sysmalloc|^__libc_"
)

def clean(s):
    s = re.sub(r"\+0x[0-9a-f]+", "", s.strip())
    s = re.sub(r"\s*\(/home/[^)]*\)", "", s)
    s = re.sub(r"\s*\[jd\d+_f[^\]]*\].*", "", s)
    return s[:120]

def phys(frames, i):
    """index of the physical (non-inlined) frame holding frame i"""
    while i < len(frames) and frames[i].endswith("(inlined)"):
        i += 1
    return min(i, len(frames) - 1)

def tier_idx(frames):
    for i, f in enumerate(frames):
        if T2.search(f):
            return "t2", i
        if T1.search(f):
            return "t1", i
        if T0.search(f):
            return "t0", i
    return "none", len(frames)

tot = 0
c1 = Counter(); c2 = Counter(); tiers = Counter()

def flush(comm, frames):
    global tot
    if comm is None or not comm_re.search(comm) or not frames:
        return
    tot += 1
    t, j = tier_idx(frames)
    tiers[t] += 1
    if mode in ("entry", "work"):
        if j == 0:
            c1[(t, "<self: JIT/interp code>")] += 1
            return
        k = j - 1
        if mode == "work":
            # walk inward from the entry through plumbing frames
            while k > 0 and (frames[k].endswith("(inlined)") or PLUMB.search(frames[k])):
                k -= 1
            k = phys(frames, k) if not PLUMB.search(frames[phys(frames, k)]) else k
        c1[(t, clean(frames[k]))] += 1
    elif mode == "self":
        c1[("", clean(frames[phys(frames, 0)]))] += 1
    else:
        rx = ALLOC if mode == "alloc" else re.compile(mode.split(":", 1)[1])
        if not rx.search(frames[0]) and not rx.search(frames[phys(frames, 0)]):
            return
        i = 0
        while i < len(frames) and (rx.search(frames[i]) or frames[i].endswith("(inlined)") and rx.search(frames[phys(frames, i)])):
            i += 1
        if i >= len(frames):
            c1[("", "<top>")] += 1
            return
        p = phys(frames, i)
        c1[("", clean(frames[p]))] += 1
        # its work entry: first non-plumbing physical frame below the JIT frame
        if j > 0:
            k = j - 1
            while k > 0 and (frames[k].endswith("(inlined)") or PLUMB.search(frames[k])):
                k -= 1
            c2[(t, clean(frames[phys(frames, k)]))] += 1
        else:
            c2[(t, "<self>")] += 1

comm = None; frames = []
for line in sys.stdin:
    if not line.strip():
        flush(comm, frames); comm = None; frames = []
        continue
    if not line.startswith((" ", "\t")):
        flush(comm, frames); frames = []
        comm = line.split()[0] if line.split() else None
        continue
    parts = line.strip().split(None, 1)
    frames.append(parts[1].strip() if len(parts) > 1 else "?")
flush(comm, frames)

import os
NREQ = float(os.environ.get("CPX_N", "0") or 0); PERIOD = float(os.environ.get("CPX_PERIOD", "200003"))
def ki(n):
    """k instructions per request for n samples (CPX_N = requests in the window)"""
    return f"{n * PERIOD / NREQ / 1000:9.1f}k " if NREQ else ""
print(f"samples {tot}; tiers " + " ".join(f"{k} {100.0 * n / tot:.1f}%" for k, n in tiers.most_common()))
hit = sum(c1.values())
print(f"matched {hit} ({100.0 * hit / max(tot, 1):.2f}% of samples)")
for (t, k), n in c1.most_common(top):
    print(f"  {ki(n)}{100.0 * n / tot:6.2f}%  {t:4s} {k}")
if c2:
    print("-- by work entry")
    for (t, k), n in c2.most_common(top):
        print(f"  {ki(n)}{100.0 * n / tot:6.2f}%  {t:4s} {k}")
