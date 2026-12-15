#!/usr/bin/env bash
# Compare jdruby's Psych with PyYAML on real YAML files (the reference interpreter on the
# box has no psych). Default set: every *.yml/*.yaml under the gem test home (locale files,
# database.yml templates, ...). Prints differing files and a summary.
#   tools/yaml_compare.sh [jdruby] [files...]          (runs on the box)
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
JD="${1:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"; shift
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
T=$(mktemp -d)
if [ $# -eq 0 ]; then
  find "$HOME/jdruby/gems-test/home/gems" \( -name '*.yml' -o -name '*.yaml' \) -size -200k | grep -v '/test/\|/spec/' | sort > "$T/files"
else
  printf '%s\n' "$@" > "$T/files"
fi
xargs -a "$T/files" "$JD" "$ROOT/tests/gems/yaml_dump.rb" > "$T/jd" 2> "$T/jd.err"
xargs -a "$T/files" python3 "$ROOT/tests/gems/yaml_dump.py" > "$T/py" 2> "$T/py.err"
python3 - "$T/jd" "$T/py" <<'EOF'
import json, sys
jd = {}
for l in open(sys.argv[1], encoding="utf-8"):
    try:
        f, d = json.loads(l); jd[f] = d
    except Exception:
        pass
same = diff = pyerr = 0
for l in open(sys.argv[2], encoding="utf-8"):
    f, d = json.loads(l)
    if isinstance(d, dict) and set(d) == {"error"}:
        pyerr += 1; continue
    if jd.get(f) == d:
        same += 1
    else:
        diff += 1
        a, b = json.dumps(jd.get(f))[:300], json.dumps(d)[:300]
        print("DIFF", f, "\n  jd:", a, "\n  py:", b)
print(f"yaml_compare: {same} same, {diff} different, {pyerr} skipped (PyYAML error)")
EOF
head -5 "$T/jd.err"
rm -rf "$T"
