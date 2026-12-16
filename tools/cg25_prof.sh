#!/usr/bin/env bash
# cg25: boot profile of `rails runner 1` (warm caches). Run on the box from the slot.
#   bash tools/cg25_prof.sh <jdruby-binary> <tag> [extra ENV=V ...]
# quiet.sh drops the environment (sudo), so everything is passed through `env`.
set -u
B="${1:?bin}"; TAG="${2:-a}"; shift 2
S="$HOME/jdruby/cg25"; W="$HOME/jdruby/cg25w"
[ -d "$W/app" ] || { cp -a "$HOME/perf1/apps/jd" "$W" || exit 3; }
E=(env JD="$B" W="$W" OUT="$W/runs" JDRUBY_LIB="$S/lib:$HOME/jdruby/stdlib-4.0" PORT=$((4100 + $$ % 300)) "$@")
cd "$S" || exit 4
"${E[@]}" bash bench/rails/run.sh jd boot 2 || exit 5     # warm the caches
for i in 1 2 3; do bash tools/quiet.sh "${E[@]}" bash bench/rails/run.sh jd boot 1; done
tail -3 "$W/runs/boot.log"
bash tools/quiet.sh "${E[@]}" PERF=/tmp/cg25_$TAG.data PERF_OPTS="--call-graph fp -F 2999" bash bench/rails/run.sh jd boot 1
sudo perf report -i /tmp/cg25_$TAG.data --no-children --sort dso,sym --stdio -g none --percent-limit 0 2>/dev/null | python3 bench/rails/buckets.py jd 45
echo "== by comm/pid"
sudo perf report -i /tmp/cg25_$TAG.data --no-children --sort pid,comm --stdio -g none 2>/dev/null | grep '%' | head
echo "== instructions"
cd "$W/app" && bash "$S/tools/quiet.sh" "${E[@]}" GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" PATH="$(dirname "$B"):$PATH" perf stat -e instructions:u "$B" bin/rails runner 1 2>&1 | grep -E "instructions|elapsed"
