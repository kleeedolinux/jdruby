#!/bin/bash
cd ~/jdruby/yj2 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
for ic in 1 0; do echo "ic=$ic"; JDRUBY_CONST_IC=$ic JDRUBY_TIER=2 timeout 1800 python3 tools/conform.py --impl $B --baseline tests/baseline.json 2>&1 | grep -viE "^\s*(pass|ok)\b" | grep -iE "time|fail|TOTAL" | head -5; done
