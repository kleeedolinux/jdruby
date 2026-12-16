#!/usr/bin/env python3
"""cg28: inclusive time of the builtin functions entered through builtin_tramp /
builtin_fast_tramp / invoke (the first non-plumbing frame below the outermost of them).
  perf script -F comm,tid,ip,sym,dso ... | python3 bench/cg28_builtins.py <comm-regex> [top]"""
import re, sys
from collections import Counter

comm_re = re.compile(sys.argv[1]); top = int(sys.argv[2]) if len(sys.argv) > 2 else 40
ENTRY = re.compile(r"call::(builtin_tramp|builtin_fast_tramp|invoke)\b")
PLUMB = re.compile(r"in_rust|call::invoke|builtin_tramp|builtin_fast_tramp|jdruby_runtime::unr|FnOnce|closure|Try>::branch|core::ops")
tot = 0; c = Counter()

def flush(comm, frames):
    global tot
    if comm is None or not comm_re.search(comm) or not frames:
        return
    tot += 1
    # innermost entry: the builtin that is running now (nested builtins count once, innermost)
    for i, f in enumerate(frames):
        if ENTRY.search(f):
            j = i - 1
            while j >= 0 and PLUMB.search(frames[j]):
                j -= 1
            name = frames[j] if j >= 0 else "<entry self>"
            c[re.sub(r"\s*\(/.*\)$", "", name)[:110]] += 1
            return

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
    frames.append(re.sub(r"\+0x[0-9a-f]+", "", parts[1].strip()) if len(parts) > 1 else "?")
flush(comm, frames)
print(f"samples {tot}; innermost builtin entered via tramp/invoke (inclusive of its callees, exclusive of nested builtins)")
for k, n in c.most_common(top):
    print(f"  {100.0 * n / tot:6.2f}%  {k}")
