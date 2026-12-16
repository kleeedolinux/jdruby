#!/usr/bin/env bash
# obj2: interleaved A/B of 'rails runner <arg>' peak RSS + wall for env settings on one binary.
#   bash bench/obj2_boot_ab.sh <bin> <app dir> <rounds> <runner arg> "ENV=a" "ENV=b" ...
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$1"; APP="$2"; R="$3"; ARG="$4"; shift 4; ENVS=("$@")
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"
echo "load $(cut -d' ' -f1-3 /proc/loadavg)"
for r in $(seq 1 "$R"); do
  for e in "${ENVS[@]}"; do
    bb="$B"; tag="$e"; case "$e" in BIN=*) bb="${e#BIN=}"; e="OBJ2_AB=1";; esac; ln -sf "$bb" "$BIN/jdruby"
    ( cd "$APP" && env $e PATH="$BIN:$PATH" /usr/bin/time -o /tmp/obj2_ab.time -f "%M %e %x" jdruby bin/rails runner $ARG > /tmp/obj2_ab.out 2>&1 )
    read -r kb wall rc < <(tail -1 /tmp/obj2_ab.time)
    echo "round $r [$tag]: $(( kb / 1024 )) MB $wall s rc=$rc $(grep -o 'obj2_load done.*' /tmp/obj2_ab.out | cut -c1-60)"
  done
done
echo "load $(cut -d' ' -f1-3 /proc/loadavg)"
