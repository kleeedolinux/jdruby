# Measuring JDRuby

Everything runs on the build box (`maria-cpu`) through `tools/box.sh <slot> '<command>'`.
The truth is always the reference interpreter, CRuby 4.0.9 at `~/jdruby/ref/bin/ruby`;
expected output is never stored by hand.

## Compatibility: `tools/conform.py`

Runs every `tests/lang/<NN_topic>/*.rb` under the reference and under a candidate and
compares stdout and exit status.

    python3 tools/conform.py --impl $CARGO_TARGET_DIR/release/jdruby
    python3 tools/conform.py --filter 03_blocks --stderr
    python3 tools/conform.py --baseline tests/baseline.json            # fails on regressions
    python3 tools/conform.py --baseline tests/baseline.json --update-baseline

Tests are small programs that print results. They must be deterministic (no time, pid,
addresses or object ids in the output) and must run cleanly under the reference. Directories
are ordered so an early implementation passes the first ones.

## Speed: `tools/bench.py`

Runs `bench/micro` and `bench/kernels` under each implementation, checks that the printed
checksums agree, and reports minimum wall time and peak memory.

    python3 tools/bench.py --impl jd=$CARGO_TARGET_DIR/release/jdruby --runs 5

The default columns are CRuby 4.0.9 with and without YJIT; the last column is the ratio of
the last implementation to the fastest of the others (below 1.00x means faster).
