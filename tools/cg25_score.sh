#!/usr/bin/env bash
# cg25: Rails scoreboard on the quiet lane, interleaved rounds: boot / test / server for
# jd (slot binary), cruby, cruby+YJIT; plus user instructions of a jd boot.
#   bash tools/cg25_score.sh <bin> <rounds> [modes...]   (modes default: boot test server)
set -u
B="${1:?bin}"; R="${2:-3}"; shift 2; MODES="${*:-boot test server}"
S="$HOME/jdruby/cg25"; WJ="$HOME/jdruby/cg25w"; WC="$HOME/jdruby/cg25wc"
[ -d "$WJ/app" ] || cp -a "$HOME/perf1/apps/jd" "$WJ" || exit 3
[ -d "$WC/app" ] || cp -a "$HOME/perf1/apps/cruby" "$WC" || exit 3
cd "$S" || exit 4
L="JDRUBY_LIB=$S/lib:$HOME/jdruby/stdlib-4.0"
env JD="$B" W="$WJ" OUT="$WJ/runs" "$L" bash bench/rails/run.sh jd boot 2 > /dev/null   # warm caches
for r in $(seq 1 "$R"); do
  for m in $MODES; do
    a=(); [ "$m" = server ] && a=(20 20)
    P=$((5000 + RANDOM % 900))
    bash tools/quiet.sh env JD="$B" W="$WJ" OUT="$WJ/runs" "$L" PORT=$P bash bench/rails/run.sh jd "$m" "${a[@]}" | grep -E "^result|runs," | sed "s/^/r$r /"
    bash tools/quiet.sh env W="$WC" OUT="$WC/runs" PORT=$((P + 1)) bash bench/rails/run.sh cruby "$m" "${a[@]}" | grep -E "^result|runs," | sed "s/^/r$r /"
    bash tools/quiet.sh env W="$WC" OUT="$WC/runs" PORT=$((P + 2)) YJIT=1 bash bench/rails/run.sh cruby "$m" "${a[@]}" | grep -E "^result|runs," | sed "s/^/r$r /"
  done
done
