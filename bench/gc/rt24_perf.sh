#!/usr/bin/env bash
# rt24: perf profile of one Rails server window (quiet lane) with binary dir
# $1; prints total samples, GC-crate share and the top GC symbols (self).
#   bash bench/gc/rt24_perf.sh <tag> <bindir> [VAR=val ...]
TAG="${1:?tag}"; BD="${2:?bindir}"; shift 2
H="$HOME/perf1/bench/rails/run.sh"
APP="$HOME/jdruby/rt24-papp-$TAG"
rm -rf "$APP"; cp -r "$HOME/perf1/apps/jd" "$APP"; rm -f "$APP"/app/tmp/pids/*.pid
OUT="$HOME/jdruby/rt24-out/p-$TAG"; rm -rf "$OUT"; mkdir -p "$OUT"
P="$OUT/perf.data"
export JDRUBY_LIB="$(cd "$(dirname "$0")/../.." && pwd)/lib:$HOME/jdruby/stdlib-4.0"
sudo sysctl -q kernel.perf_event_paranoid=-1
bash "$(dirname "$0")/../../tools/quiet.sh" env "$@" W="$APP" JD="$BD/jdruby" PORT=$((24000 + RANDOM % 1000)) \
  PERF="$P" PERF_OPTS="-F 999 ${RT24_G:+--call-graph fp}" OUT="$OUT" timeout 300 bash "$H" jd server 20 20 2>&1 | grep -E "^result"
sudo perf report -i "$P" --no-children --sort dso,sym --stdio -g none --percent-limit 0.15 2>/dev/null \
  | grep -v "^#" | grep -v "^$" > "$OUT/top.txt"
echo "== top 25 overall"; head -25 "$OUT/top.txt"
echo "== gc symbols (jdruby_gc:: / mimalloc / madvise / mmap)"
grep -E "jdruby_gc|mi_|madvise|munmap|mmap|page_fault|clear_page" "$OUT/top.txt" | head -45
awk '/jdruby_gc/ {gsub("%","",$1); s+=$1} END {print "jdruby_gc self total %:", s}' "$OUT/top.txt"
for s in ${RT24_ANN:-}; do
  echo "== annotate $s (lines >= 0.8%)"
  sudo perf annotate -i "$P" --stdio -l "$s" 2>/dev/null | grep -E "^\s+[0-9]+\.[0-9]+" | awk '$1+0 >= 0.8' | head -40
done
for s in ${RT24_CALLERS:-}; do
  echo "== callers of $s"
  sudo perf report -i "$P" --no-children --stdio -S "$s" -G --percent-limit 0.3 2>/dev/null | grep -v "^#" | grep -v "^$" | head -60
done
sudo rm -f "$P" "$P.old"; rm -rf "$APP"
