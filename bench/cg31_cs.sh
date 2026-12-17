#!/usr/bin/env bash
# cg31 (copy of cg30_cs.sh, own app dir/port): Rails server run (bench/rails/run.sh jd server) with the compile
# server's CPU ticks and peak RSS sampled, and its job log (JDRUBY_JIT_SERVER_LOG).
#   bash bench/cg30_cs.sh <jdruby> <outdir> [secs] [warm] [VAR=val ...]
# run under tools/quiet.sh for measurements.
set -u
B="$1"; O="$2"; S="${3:-20}"; WM="${4:-20}"; shift 4 2>/dev/null || shift $#
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p "$O" ~/cg31b; rm -f "$O"/cs_*.txt
for impl in jd; do [ -d ~/cg31b/app-srv$impl ] || { cp -r ~/perf1/apps/$impl ~/cg31b/app-srv$impl; rm -f ~/cg31b/app-srv$impl/app/tmp/pids/*.pid; }; done
(
  while :; do
    for p in $(pgrep -u "$(id -u)" -f -- '--compile-server' 2>/dev/null); do
      # only servers of this binary (other workers run their own on the box)
      [ "$(readlink /proc/$p/exe 2>/dev/null)" = "$(readlink -f "$B")" ] || continue
      st=$(cut -d' ' -f14,15 /proc/$p/stat 2>/dev/null) || continue
      [ -n "$st" ] || continue
      r=$(awk '/VmHWM/ {print $2}' /proc/$p/status 2>/dev/null)
      echo "$(date +%s.%N) $p $st ${r:-0}" >> "$O/cs_samples.txt"
    done
    sleep 0.2
  done
) &
SAM=$!
cd ~/perf1 || exit 1
env W="$HOME/cg31b/app-srvjd" OUT="$O" PORT=${PORT:-29120} JD="$B" JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0" JDRUBY_JIT_SERVER_LOG=1 "$@" \
  bash "$SLOT/bench/rails/run.sh" jd server "$S" "$WM" 2>&1 | grep -vE '^  count_objects'
kill $SAM 2>/dev/null; wait $SAM 2>/dev/null
# per pid: last utime+stime ticks, max HWM
awk '{k=$2; t[k]=$3+$4; if ($5>h[k]) h[k]=$5} END {for (k in t) {T+=t[k]; if (h[k]>H) H=h[k]; n++} printf "cs: pids %d cpu %.2f s peak_rss %d MB\n", n, T/100, H/1024}' "$O/cs_samples.txt" 2>/dev/null
grep -c '^jdruby-cs-job' "$O/server.log" | sed 's/^/cs jobs: /'
