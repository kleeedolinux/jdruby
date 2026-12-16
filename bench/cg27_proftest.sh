#!/usr/bin/env bash
# cg27: perf profile of a Rails run.sh mode (test | boot): bash tools/quiet.sh bash bench/cg27_proftest.sh <tag> <mode>
set -u
TAG=$1; MODE=${2:-test}
D=~/cg27prof/$TAG; rm -rf "$D"; mkdir -p "$D/bin"
cp ~/cg27b/jdruby "$D/bin/jdruby"
export JD=$D/bin/jdruby JDRUBY_LIB=$HOME/jdruby/cg27/lib:$HOME/jdruby/stdlib-4.0 JDRUBY_PERFMAP=1
cd ~/perf1 || exit 1
OUT=$D PERF=$D/perf.data PERF_OPTS="-F 1999" timeout 400 bash bench/rails/run.sh jd $MODE 1 > "$D/run.txt" 2>&1
echo "rc=$?"; grep -a '^result' "$D/run.txt"
sudo perf report -i "$D/perf.data" --no-children --sort dso,sym --stdio -g none --percent-limit 0 2>/dev/null > "$D/report.txt"
python3 ~/jdruby/cg27/bench/rails/buckets.py jd 30 < "$D/report.txt"
