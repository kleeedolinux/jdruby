#!/usr/bin/env bash
# Compare frozen builds on the benchmark host, keeping JIT caches separate.
# A sibling lib/jdruby and jdruby-ext travel with each binary. For a bare
# binary use the checkout's Ruby library.
#   bash bench/rails/compare.sh OUT before=/path/to/jdruby after=/path/to/jdruby yjit cruby
set -euo pipefail
cd "$(dirname "$0")/../.."
dest=${1:?output directory}; shift
mkdir -p "$dest"
dest=$(realpath "$dest")
rounds=${ROUNDS:-3}
warm=${WARM:-20}
seconds=${SECONDS_PER_RUN:-20}
declare -a names
declare -A impl
for spec in "$@"; do
  name=${spec%%=*}
  [[ $name =~ ^[a-zA-Z][a-zA-Z0-9_-]*$ ]] || exit 2
  dir="$dest/$name"
  mkdir "$dir" # refuse duplicate labels or stale results
  names+=("$name")
  case "$spec" in
    yjit|cruby) impl[$name]=cruby ;;
    *=*)
      impl[$name]=jd
      src=$(realpath "${spec#*=}")
      base=$(dirname "$src")
      cp "$src" "$dir/jdruby"
      if [[ -d "$base/lib/jdruby" ]]; then
        cp -a "$base/lib" "$dir/lib"
      else
        cp -a "$PWD/lib" "$dir/lib"
      fi
      if [[ -d "$base/jdruby-ext" ]]; then
        cp -a "$base/jdruby-ext" "$dir/"
      fi
      sha256sum "$dir/jdruby"
      ;;
    *) echo "expected label=binary, yjit or cruby" >&2; exit 2 ;;
  esac
  cp -a "$HOME/perf1/apps/${impl[$name]}" "$dir/work"
  rm -f "$dir"/work/app/tmp/pids/*.pid
done
(( ${#names[@]} >= 2 && rounds > 0 && warm > 0 && seconds > 0 ))
for ((r=0; r<=rounds; r++)); do
  # Round zero primes the persistent caches. Rotate the starting position.
  for ((i=0; i<${#names[@]}; i++)); do
    name=${names[(i+r)%${#names[@]}]}
    dir="$dest/$name"
    out="$dir/run$r"
    mkdir "$out"
    yjit=()
    if [[ $name == yjit ]]; then yjit=(YJIT=1); fi
    bash tools/quiet.sh env "${yjit[@]}" W="$dir/work" JD="$dir/jdruby" \
      OUT="$out" XDG_CACHE_HOME="$dir/cache" PORT=$((25000 + RANDOM % 1500)) \
      JDRUBY_LIB="$dir/lib:$HOME/jdruby/stdlib-4.0" \
      timeout 400 bash bench/rails/run.sh "${impl[$name]}" server "$seconds" "$warm" \
      > "$out/summary" 2>&1
    for phase in warm load; do
      grep -Eq 'GET [1-9][0-9]* POST [1-9][0-9]* bad 0 -> [0-9.]+ req/s' "$out/$phase.log" ||
        { echo "invalid load in $out/$phase.log" >&2; exit 1; }
    done
    grep -Eq '^result .* peak [1-9][0-9]* MB ' "$out/summary"
    echo "r$r $name $(grep '^result ' "$out/summary")"
    echo "r$r $name $(grep '^latency ' "$out/summary")"
  done
done
