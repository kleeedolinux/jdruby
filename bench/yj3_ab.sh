#!/usr/bin/env bash
# yj3: interleaved A/B of env switches on the quiet lane, Rails server req/s.
#   bash bench/yj3_ab.sh <rounds> "A_ENV" "B_ENV" [more configs; "yjit" / "cruby" select CRuby]
# Each config is a space-separated env list ("-" = none).
set -u
N=$1; shift
SLOT=~/jdruby/yj3
cd ~/perf1
for r in $(seq 1 "$N"); do
  for cfg in "$@"; do
    case "$cfg" in
      yjit) out=$(bash $SLOT/tools/quiet.sh env YJIT=1 PORT=$((5100 + RANDOM % 800)) OUT=/tmp/yj3_ab W=$HOME/yj3/apps/cruby bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -a '^result') ;;
      cruby) out=$(bash $SLOT/tools/quiet.sh env PORT=$((5100 + RANDOM % 800)) OUT=/tmp/yj3_ab W=$HOME/yj3/apps/cruby bash bench/rails/run.sh cruby server 20 20 2>&1 | grep -a '^result') ;;
      *) e=$cfg; [ "$e" = - ] && e=""
         out=$(bash $SLOT/tools/quiet.sh env $e JD=$HOME/yj3/bin/jdruby JDRUBY_LIB=$HOME/yj3/lib:$HOME/jdruby/stdlib-4.0 PORT=$((5100 + RANDOM % 800)) OUT=/tmp/yj3_ab W=$HOME/yj3/apps/jd bash bench/rails/run.sh jd server 20 20 2>&1 | grep -a '^result\|gcstat') ;;
    esac
    echo "r$r [$cfg] $(echo "$out" | sed -E 's/.*-> ([0-9.]+ req\/s).*/\1/; s/.*allocated objs [0-9]+ \(([0-9]+)\/request.*/\1 obj\/req/' | tr '\n' ' ')"
  done
done
