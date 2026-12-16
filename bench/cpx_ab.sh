#!/usr/bin/env bash
# cpx (from cg28_ab.sh; CPX_WARM, CPX_SECS override 20/20): interleaved lane A/B of the Rails server (req/s) for one jdruby binary
# with different environments.
#   bash bench/cg28_ab.sh <binary> <rounds> <mode> name=VAR=val,VAR2=val ...   (mode: server|boot|test)
# "name=" alone = no extra env. "yjit=" / "cruby=" run CRuby (+YJIT).
B="${1:?binary}"; N="${2:?rounds}"; MODE="${3:?mode}"; shift 3
SLOT="$(cd "$(dirname "$0")/.." && pwd)"
R=~/perf1/bench/rails; mkdir -p "$R"; cp "$SLOT"/bench/rails/* "$R/"
mkdir -p ~/cpxsb/bin; cmp -s "$B" ~/cpxsb/bin/jdruby || { cp "$B" ~/cpxsb/bin/jdruby.new && mv ~/cpxsb/bin/jdruby.new ~/cpxsb/bin/jdruby; }
md5sum ~/cpxsb/bin/jdruby | cut -c1-8
for impl in jd cruby; do
  [ -d ~/cpxsb/app-$impl ] || { cp -r ~/perf1/apps/$impl ~/cpxsb/app-$impl; rm -f ~/cpxsb/app-$impl/app/tmp/pids/*.pid; }
done
cd ~/perf1
for r in $(seq 1 "$N"); do
  for cfg in "$@"; do
    name="${cfg%%=*}"; envs="${cfg#*=}"; E=()
    IFS=',' read -ra kv <<< "$envs"; for x in "${kv[@]}"; do [ -n "$x" ] && E+=("$x"); done
    case "$name" in
      yjit) I=cruby; E+=(YJIT=1) ;;
      cruby) I=cruby ;;
      *) I=jd ;;
    esac
    case "$MODE" in server) A=(server ${CPX_SECS:-20} ${CPX_WARM:-20}) ;; boot) A=(boot 3) ;; test) A=(test) ;; esac
    out=$(bash "$SLOT/tools/quiet.sh" env W="$HOME/cpxsb/app-$I" JD="$HOME/cpxsb/bin/jdruby" JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0" \
      PORT=$((27700 + RANDOM % 300)) OUT="$HOME/cpxsb/out-$name" "${E[@]}" timeout 400 bash "$R/run.sh" $I "${A[@]}" 2>&1 | grep -E '^result' | tail -1)
    echo "r$r $name: $(echo "$out" | sed -E 's/.*-> ([0-9.]+ req\/s).*peak ([0-9]+ MB).*/\1 peak \2/; s/^result //')"
  done
done
