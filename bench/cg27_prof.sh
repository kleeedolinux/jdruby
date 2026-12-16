#!/usr/bin/env bash
# cg27: Rails server request-path profile (perf, JIT names incl. tier 2).
#   bash tools/quiet.sh bash bench/cg27_prof.sh <tag> [warm] [secs]
# Binary from ~/cg27b/jdruby, lib from ~/jdruby/cg27/lib. Output ~/cg27prof/<tag>.
set -u
TAG=$1; WARM=${2:-20}; SECS=${3:-20}
D=~/cg27prof/$TAG; rm -rf "$D"; mkdir -p "$D/bin"
cp ~/cg27b/jdruby "$D/bin/jdruby"
export JD=$D/bin/jdruby JDRUBY_LIB=$HOME/jdruby/cg27/lib:$HOME/jdruby/stdlib-4.0 JDRUBY_PERFMAP=1
cd ~/perf1 || exit 1
OUT=$D PERF=$D/perf.data PERF_OPTS="--call-graph fp -F 999" PORT=$((6100 + RANDOM % 300)) \
  timeout 400 bash bench/rails/run.sh jd server "$WARM" "$SECS" > "$D/run.txt" 2>&1
echo "rc=$?"
grep -a '^result\|gcstat' "$D/run.txt"
sudo perf report -i "$D/perf.data" --no-children --sort dso,sym --stdio -g none --percent-limit 0 2>/dev/null > "$D/report.txt"
python3 ~/jdruby/cg27/bench/rails/buckets.py jd 40 < "$D/report.txt" > "$D/buckets.txt"
cat "$D/buckets.txt"
