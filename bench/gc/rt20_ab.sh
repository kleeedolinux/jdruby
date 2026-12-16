#!/usr/bin/env bash
# rt20: interleaved Rails server A/B of one binary by env.
# Usage: bash bench/gc/rt20_ab.sh <rounds> "<envA>" "<envB>" [yjit]
# Prints per run: result/gcstat lines and young pause percentiles.
R="${1:-3}"; A="$2"; B="$3"; Y="${4:-}"
H="$HOME/perf1/bench/rails/run.sh"
for r in $(seq "$R"); do
  for v in A B; do
    if [ $v = A ]; then E="$A"; else E="$B"; fi
    echo "== round $r $v ($E) load $(cut -d' ' -f1-3 /proc/loadavg)"
    # shellcheck disable=SC2086
    bash bench/gc/rt20_server.sh "ab$r$v" 1000 $E 2>&1 | grep -E "result|gcstat|pauses (all|young)|stacks|logged" | cut -c1-300
  done
  if [ -n "$Y" ]; then
    [ -d "$HOME/jdruby/rt20-perfapp-cruby" ] || cp -r "$HOME/perf1/apps/cruby" "$HOME/jdruby/rt20-perfapp-cruby"
    echo "== round $r yjit load $(cut -d' ' -f1-3 /proc/loadavg)"
    W="$HOME/jdruby/rt20-perfapp-cruby" YJIT=1 PORT=$((30000 + RANDOM % 9000)) OUT="$HOME/jdruby/rt20-out/yjit$r" timeout 300 bash "$H" cruby server 20 20 2>&1 | grep -E "^result|gcstat" | cut -c1-300
  fi
done
