#!/usr/bin/env bash
# rt18 final hand-back checks on one binary (run on the box from the slot).
#   bash bench/gc/rt18_final.sh <binary> <out-dir>
set -u
J="$1"; O="$2"; mkdir -p "$O"
cd "$(dirname "$0")/../.."
p() { echo "$(date +%T) $* (load $(cut -d' ' -f1-3 /proc/loadavg))" >> "$O/progress.log"; }
p start gc-x50
fails=0; hangs=0
# (the binary's basename must be `jdruby`: rails new writes it into the bin/ shebangs)
for i in $(seq "${GC_RUNS:-50}"); do
  timeout 300 cargo test --release -p jdruby-gc > "$O/gc_$i.log" 2>&1; rc=$?
  if [ $rc -eq 124 ]; then hangs=$((hangs+1)); elif [ $rc -ne 0 ]; then fails=$((fails+1)); else rm -f "$O/gc_$i.log"; fi
done
echo "gc unit x50 release: fails=$fails hangs=$hangs" > "$O/gc.log"
p start handback
bash bench/gc/handback.sh "$J" 10 > "$O/handback.log" 2>&1
p start rails-app-x3
for i in 1 2 3; do
  JD="$J" W="$HOME/jdruby/rt18-rails" PORT=$((3690 + i)) bash tools/gem_rails_app.sh > "$O/rails_app_$i.log" 2>&1
done
p start allocstats-rails
APP="$HOME/jdruby/rt18-rails/app" bash bench/gc/allocstats.sh "$J" "$O/alloc" > "$O/allocstats.log" 2>&1
p start bench
python3 tools/bench.py --impl jd="$J" --runs 5 > "$O/bench.log" 2>&1
p done
