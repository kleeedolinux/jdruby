#!/usr/bin/env bash
# yj4: interleaved A/B on the quiet lane, Rails server req/s + objects/request.
#   bash bench/yj4_ab.sh <rounds> "A_ENV" "B_ENV" ... ("yjit"/"cruby" select CRuby, "-" = no env)
set -u
N=$1; shift
SLOT=~/jdruby/yj4
mkdir -p ~/perf1/bench/rails ~/yj4w/bin
cp "$SLOT"/bench/rails/* ~/perf1/bench/rails/
cp "$CARGO_TARGET_DIR/release/jdruby" ~/yj4w/bin/jdruby
cd ~/perf1 || exit 1
for r in $(seq 1 "$N"); do
  for cfg in "$@"; do
    P=$((5100 + RANDOM % 800))
    case "$cfg" in
      yjit) out=$(bash $SLOT/tools/quiet.sh env YJIT=1 PORT=$P OUT=/tmp/yj4_ab bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -a '^result') ;;
      cruby) out=$(bash $SLOT/tools/quiet.sh env PORT=$P OUT=/tmp/yj4_ab bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -a '^result') ;;
      *) e=$cfg; [ "$e" = - ] && e=""
         out=$(bash $SLOT/tools/quiet.sh env $e JD=$HOME/yj4w/bin/jdruby JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=/tmp/yj4_ab bash bench/rails/run.sh jd server 20 20 2>&1 | grep -a '^result\|gcstat') ;;
    esac
    echo "r$r [$cfg] $(echo "$out" | tr '\n' ' ' | cut -c1-400)"
  done
done
