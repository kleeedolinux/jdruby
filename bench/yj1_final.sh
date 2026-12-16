#!/usr/bin/env bash
# yj1: final verification on one build (box only)
cargo build --release -p jdruby 2>&1 | grep -E "^error" -A9
bash bench/yj1_check.sh
export JD=$CARGO_TARGET_DIR/release/jdruby PORT=3799
for i in 1 2 3; do
  export W=$HOME/jdruby/yj1-final-$i
  rm -rf "$W"
  echo "=== rails $i BBV=1 load: $(cut -d' ' -f1-3 /proc/loadavg)"
  JDRUBY_BBV=1 timeout 3600 bash tools/gem_rails_app.sh 2>&1 | grep -E "^FAIL|measure boot|rails test|server_peak|fails:" | tr '\n' ' '
  grep -h "req/s" "$W"/logs/load_30s* | tail -1
done
