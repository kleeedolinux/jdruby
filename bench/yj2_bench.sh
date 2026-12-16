cd ~/jdruby/yj2 || exit 1
B=$CARGO_TARGET_DIR/release/jdruby
timeout 3000 python3 tools/bench.py --impl "jd=$B" --impl "jdoff=env JDRUBY_CONST_IC=0 JDRUBY_SUPER_CACHE=0 JDRUBY_TRACE_NEUTRAL=0 $B" --runs 5 2>&1 | tail -40
