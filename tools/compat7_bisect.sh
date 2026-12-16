#!/usr/bin/env bash
# compat7: run one Rails PG test file on a binary with each kill switch; print rc + tail.
#   bash tools/compat7_bisect.sh <binary> <lib> <file> [switch...]
B=$1; L=$2; F=$3; shift 3
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GH=$(ls -d ~/compat6w/gems* 2>/dev/null | head -1)
export GEM_HOME=${GEM_HOME:-$GH} GEM_PATH=${GEM_PATH:-$GH}
for sw in "${@:-NONE=1}"; do
  out=$(env $sw JDRUBY_LIB_OVERRIDE=1 RAILS_SRC=~/compat6w/rails-pg ARCONN=postgresql JD=$B TMO=400 \
    bash -c "export JDRUBY_LIB=$L:\$HOME/jdruby/stdlib-4.0; cd ~/compat6w/rails-pg/activerecord && BUNDLE_GEMFILE=$ROOT/tests/gems/rails_suite/Gemfile PARALLEL_WORKERS=1 NO_FORK=1 timeout -k 5 400 $B -Ilib -Itest $F" 2>&1)
  rc=$?
  echo "== $sw rc=$rc :: $(echo "$out" | grep -E 'runs,|Segmentation|abort|panicked' | head -3 | tr '\n' ' ')"
done
