#!/usr/bin/env bash
# rt23: tools/bench.py in the quiet lane, given binaries/variants vs CRuby + YJIT.
#   bash bench/gc/rt23_bench.sh <runs> "<name>=<command>" ...
# e.g. "jd=$B" "jdc=env JDRUBY_GC_CONCURRENT=1 $B"
R="${1:-5}"; shift
args=()
for s in "$@"; do args+=(--impl "$s"); done
export JDRUBY_LIB="$(cd "$(dirname "$0")/../.." && pwd)/lib:$HOME/jdruby/stdlib-4.0"
bash "$(dirname "$0")/../../tools/quiet.sh" python3 tools/bench.py "${args[@]}" --runs "$R"
