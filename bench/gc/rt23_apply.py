#!/usr/bin/env python3
"""rt23: apply exact-text edits to a tree.  usage: rt23_apply.py <root> <patch.py>...
A patch file defines EDITS = [(relpath, old, new), ...]; each `old` must occur
exactly once (or `new` already be present, then the edit is skipped)."""
import sys, os

def main():
    root = sys.argv[1]
    bad = 0
    for pf in sys.argv[2:]:
        env = {}
        with open(pf, encoding="utf-8") as f:
            exec(compile(f.read(), pf, "exec"), env)
        for i, (rel, old, new) in enumerate(env["EDITS"]):
            path = os.path.join(root, rel)
            with open(path, encoding="utf-8", newline="") as f:
                s = f.read()
            n = s.count(old)
            if n == 1:
                s = s.replace(old, new)
                with open(path, "w", encoding="utf-8", newline="") as f:
                    f.write(s)
            elif n == 0 and new in s:
                print(f"{pf}#{i} {rel}: already applied")
            else:
                print(f"{pf}#{i} {rel}: old text found {n} times", file=sys.stderr)
                bad += 1
    sys.exit(1 if bad else 0)

main()
