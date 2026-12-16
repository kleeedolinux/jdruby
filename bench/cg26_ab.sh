#!/usr/bin/env bash
# cg26: interleaved A/B of two jdruby binaries on the quiet lane (Rails boot + server).
#   bash bench/cg26_ab.sh <binA> <binB> <lib dir> [rounds] [modes]
set -u
A="$1"; B="$2"; LIB="$3"; N="${4:-3}"; MODES="${5:-boot server}"
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
mkdir -p ~/perf1/bench/rails /tmp/cg26_abA /tmp/cg26_abB
cp "$SLOT"/bench/rails/* ~/perf1/bench/rails/
cp "$A" /tmp/cg26_abA/jdruby; cp "$B" /tmp/cg26_abB/jdruby
cd ~/perf1 || exit 1
Q() { local d="$1"; shift; bash "$SLOT/tools/quiet.sh" env JD="$d/jdruby" JDRUBY_LIB="$LIB:$HOME/jdruby/stdlib-4.0" "$@" < /dev/null; }
for d in /tmp/cg26_abA /tmp/cg26_abB; do Q $d bash bench/rails/run.sh jd boot 1 >/dev/null 2>&1; done
for r in $(seq 1 "$N"); do
  for d in /tmp/cg26_abA /tmp/cg26_abB; do
    for m in $MODES; do
      case $m in
        boot) Q $d bash bench/rails/run.sh jd boot 3 2>&1 | grep '^result' | sed "s|^|$r $d |" ;;
        server) Q $d bash bench/rails/run.sh jd server 20 20 2>&1 | grep -E '^result' | sed "s|^|$r $d |" ;;
        test) Q $d bash bench/rails/run.sh jd test 2>&1 | grep '^result' | sed "s|^|$r $d |" ;;
      esac
    done
  done
done
