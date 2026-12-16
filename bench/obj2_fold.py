#!/usr/bin/env python3
"""obj2: attribute heaptrack folded stacks (leaked = live at exit) to jdruby functions/subsystems.
usage: obj2_fold.py file.folded [top]"""
import sys, re, collections

SKIP = re.compile(r"^(alloc::|core::|std::|hashbrown::|<alloc::|<core::|<std::|<hashbrown::|__rust|malloc|calloc|realloc|operator new|"
                  r"<T as |<\[|<&|indexmap::|smallvec::|<smallvec|<indexmap|\?\?|_start|main$|__libc)")

def clean(f):
    f = re.sub(r"::h[0-9a-f]{16}$", "", f)
    f = re.sub(r"\{\{closure\}\}", "{c}", f)
    return f

def owner(frames):
    """deepest frame (closest to the allocation) that belongs to jdruby, skipping generic helpers."""
    for f in reversed(frames):
        c = clean(f)
        if SKIP.match(c):
            continue
        if "jdruby" in c:
            return c
    # non-jdruby native code: name the first non-skipped frame from the leaf
    for f in reversed(frames):
        c = clean(f)
        if not SKIP.match(c):
            return "[native] " + c
    return "[unknown]"

def subsystem(fn):
    m = re.search(r"(jdruby_[a-z_]+)::([a-z_0-9]+)", fn)
    if m:
        return m.group(1) + "::" + m.group(2)
    if fn.startswith("[native]"):
        n = fn[9:]
        for k, v in (("onig", "oniguruma"), ("sqlite", "sqlite3"), ("llvm", "llvm"), ("LLVM", "llvm"), ("dl_", "ld.so"), ("_dl", "ld.so")):
            if k in n:
                return "[native] " + v
        return "[native] other"
    return fn

def main():
    path = sys.argv[1]; top = int(sys.argv[2]) if len(sys.argv) > 2 else 45
    by_fn = collections.Counter(); by_sub = collections.Counter(); total = 0
    for line in open(path, errors="replace"):
        line = line.rstrip("\n")
        if not line: continue
        st, _, cost = line.rpartition(" ")
        try: c = int(cost)
        except ValueError: continue
        frames = st.split(";")
        o = owner(frames)
        by_fn[o] += c; by_sub[subsystem(o)] += c; total += c
    MB = 1 << 20
    print(f"TOTAL live at exit: {total/MB:.1f} MB")
    print("-- by subsystem (crate::module)")
    for k, v in by_sub.most_common(30):
        print(f"{v/MB:8.2f} MB {100*v/total:5.1f}%  {k}")
    print("-- by owning function")
    for k, v in by_fn.most_common(top):
        print(f"{v/MB:8.2f} MB {100*v/total:5.1f}%  {k[:180]}")

main()
