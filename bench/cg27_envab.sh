#!/usr/bin/env bash
# cg27 (copy of cg26_envab): one binary, two environments, interleaved on the quiet lane.
#   bash bench/cg27_envab.sh <bin> <lib dir> <rounds> <mode> "<envA>" "<envB>"
set -u
B="$1"; LIB="$2"; N="$3"; M="$4"; EA="$5"; EB="$6"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/perf1/bench/rails /tmp/cg27_envab
cp "$SLOT"/bench/rails/* ~/perf1/bench/rails/
cp "$B" /tmp/cg27_envab/jdruby
cd ~/perf1 || exit 1
for r in $(seq 1 "$N"); do
  for e in "$EA" "$EB"; do
    case $M in
      boot) a="boot 3" ;; server) a="server 20 20" ;; *) a="$M" ;;
    esac
    bash "$SLOT/tools/quiet.sh" env JD=/tmp/cg27_envab/jdruby JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" $e bash bench/rails/run.sh jd $a < /dev/null 2>&1 | grep '^result' | sed "s|^|$r [$e] |"
  done
done
