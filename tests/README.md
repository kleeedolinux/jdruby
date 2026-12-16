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

## Crashes: `tools/crash_campaign.sh`

Runs one scenario many times in parallel and keeps every abnormal exit (signal, abort,
panic, `JDGC:` message, timeout) with its exit status, command, env and the
`JDRUBY_SEGV_BT=1` backtrace (`$OUT/fail<i>.log`, work dir kept as `$OUT/keep<i>`).
Run it before landing anything that touches the GC, caches, the JIT or fork/threads.
Freeze the binary first (copy it and `lib/` to a private dir) so other uploads do not
change it mid-run; keep the parallel total around 12-20 on the box.

    JD=~/jdruby/<slot>-bin/jdruby bash tools/crash_campaign.sh app_flow 80 12
    bash tools/crash_campaign.sh bundle_cold 120 6        # fresh XDG cache per run
    bash tools/crash_campaign.sh fork_threads 600 7 JDRUBY_GC_THREADS=0
    bash tools/crash_campaign.sh "cmd:cd $APP && jdruby bin/rails generate mailer M$RUN --pretend" 1200 4

Scenarios: `bundle_cold`, `bundle_warm`, `concerns`, `attr_thread` (Rails test files),
`conform_stress`, `stdlib_stress` (`JDRUBY_GC_STRESS=1`), `fork_threads`, `cache_share`
(shared cache dir), `app_flow` (`tools/gem_rails_app.sh`), or `cmd:<shell>` (`$W` work dir,
`$RUN` run number, `$PORT` free port). Extra `VAR=val` arguments are exported (use them
with the kill switches to bisect).
Related checks: `bench/crash1_fork_sweep.rb` (fork while the GC sweeper holds the heap
lock) and `bench/crash1_cache_corrupt.sh <jdruby>` (every on-disk cache entry truncated or
corrupted: each run must still give the right output).
Summary line: `<scenario>: F bad of N, C crashes` (crash = signal, abort, panic, `JDGC:`
message or timeout; the other failures are ordinary errors, e.g. a port clash). For a GC
suspect, add `JDRUBY_GC_VERIFY=1` (aborts at the first collection that leaves a reachable
object unmarked, with class / String bytes / Hash size of both ends) and
`JDRUBY_GC_WATCH=<hex address>|1` (in-memory log of every card, adoption, retirement and
card scan event of one large object, printed with the verifier report; `1` follows the
entry buffer of the hidden String#-@ table).
