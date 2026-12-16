#!/usr/bin/env bash
# cg25: interleaved A/B of `rails runner 1` on the quiet lane: wall, peak RSS, user instructions.
#   bash tools/cg25_ab.sh <bin> <rounds> name=ENV=V,ENV=V ...   (name=- : no extra env)
set -u
B="${1:?bin}"; R="${2:-3}"; shift 2
S="$HOME/jdruby/cg25"; W="$HOME/jdruby/cg25w"
[ -d "$W/app" ] || { cp -a "$HOME/perf1/apps/jd" "$W" || exit 3; }
G="$HOME/jdruby/gems-test/home"
D="$(mktemp -d)"; ln -s "$B" "$D/jdruby"; trap 'rm -rf "$D"' EXIT
cd "$S" || exit 4
for c in "$@"; do  # warm every configuration's caches twice
  ex=$(echo "${c#*=}" | tr ',' ' '); [ "$ex" = "-" ] && ex=""
  for k in 1 2; do ( cd "$W/app" && env GEM_HOME="$G" GEM_PATH="$G" JDRUBY_LIB="$S/lib:$HOME/jdruby/stdlib-4.0" PATH="$D:$PATH" $ex timeout 120 jdruby bin/rails runner 1 >/dev/null 2>&1 ) || echo "warm rc=$? $c"; done
done
for r in $(seq 1 "$R"); do
  for c in "$@"; do
    n="${c%%=*}"; ex=$(echo "${c#*=}" | tr ',' ' '); [ "$ex" = "-" ] && ex=""
    bash tools/quiet.sh env JD="$B" W="$W" OUT="$W/runs" JDRUBY_LIB="$S/lib:$HOME/jdruby/stdlib-4.0" $ex bash bench/rails/run.sh jd boot 1 | sed "s/^result/result $n r$r/"
    i=$(cd "$W/app" && bash "$S/tools/quiet.sh" sudo perf stat -x, -e instructions:u,instructions:k,task-clock -- sudo -u "$(id -un)" env HOME="$HOME" GEM_HOME="$G" GEM_PATH="$G" JDRUBY_LIB="$S/lib:$HOME/jdruby/stdlib-4.0" PATH="$D:$PATH" $ex jdruby bin/rails runner 1 2>&1 >/dev/null | grep -E "instructions|task-clock" | cut -d, -f1 | tr "
" " ")
    echo "instr $n r$r $i"
  done
done
