# Rails benchmark harness

The [current measurements](../../docs/jdgc.md) compare JDRuby with CRuby
4.0.9, with and without YJIT. The fixture is a generated Rails development
application with Author and Post scaffolds, a mailer, a job, SQLite and
Propshaft. Run the scripts from a checkout on the benchmark host.

## Preparing the fixtures

`setup.sh` runs `tools/gem_rails_app.sh` once per interpreter. It creates
the app, installs gems, runs generators, migrates the database, runs the
app tests and exercises the server. Check the logs for `fails: 0` before
benchmarking. The default work directories are `~/perf1/apps/jd` and
`~/perf1/apps/cruby`.

```sh
export JD="$CARGO_TARGET_DIR/release/jdruby"
export JDRUBY_LIB="$PWD/lib:$HOME/jdruby/stdlib-4.0"
bash bench/rails/setup.sh jd
bash bench/rails/setup.sh cruby
```

## Measuring a single build

```sh
bash bench/rails/run.sh jd boot 3
bash bench/rails/run.sh jd test
bash bench/rails/run.sh jd server 20 20
YJIT=1 bash bench/rails/run.sh cruby server 20 20
```

`tools/rails_load.rb` sends four GETs per POST on six persistent connections.
It measures completed HTTP requests with the monotonic clock and reports
the median, p95, p99 and maximum across clients. The measured window
excludes warm-up. For a single run, the first server argument sets the
duration in seconds and the second sets the warm-up.

`result` includes requests per second, the server process's peak RSS
(`VmHWM`, in MiB) and the host load average. The server harness installs
`perf1_stop.rb` to take two snapshots and shut down cleanly for exit statistics.
The change in `GC.stat` gives collections, GC time and allocation counts
in the measured window. Each snapshot also calls `ObjectSpace.count_objects`.

## Comparing builds

```sh
JDRUBY_GC_STATS=1 bash bench/rails/compare.sh target/rails-trials \
  before="$PREVIOUS/jdruby" after="$CURRENT/jdruby" yjit cruby
```

Each build gets a separate copy of the application and a separate JIT
cache. The wrapper checks successful GETs and POSTs, rejects errors,
primes caches in round zero and rotates the order for each measured round.
`ROUNDS`, `WARM` and `SECONDS_PER_RUN` default to 3, 20 and 20 respectively.
Use a fresh destination for each comparison. The per-run `summary`,
`load.log` and `server.log` files keep the unaggregated measurements.

Every server run starts from the same empty, migrated development DB (snapshot
`$W/db0`). The load creates posts and `/posts` lists all of them, so without this reset
req/s drops from run to run (we measured 31 -> 12 req/s over 5 runs).

Environment:
- `JD=<binary>`: the jdruby to test. The default is `~/perf1/bin/jdruby`, a frozen copy
  so that rebuilds of target-main do not change the numbers between runs. To test your fix,
  point `JD` at your slot's binary and set `JDRUBY_LIB=<your slot>/lib:$HOME/jdruby/stdlib-4.0`.
- `JDRUBY_*`: passed through, e.g. `JDRUBY_GC_STATS=1 JDRUBY_MEM_STATS=1 JDRUBY_STATS=1`.
  For a server run, the reports are at the end of `$OUT/server.log`.
- `OUT=<dir>`: where the logs go (default `$W/runs`). `PORT`: the default is derived from
  the PID.
- `PERF=<file.data>`: record with `sudo perf record $PERF_OPTS`. The default options are
  `-g -F 999`; use `--call-graph fp -F 999` with a frame-pointer build. For a server run,
  perf attaches after the warm-up and records only the measured window. Then:
  `sudo perf report -i X.data --no-children --sort dso,sym --stdio -g none --percent-limit 0 | python3 bench/rails/buckets.py jd 40`
  (add `--comm jdruby` to look at the main thread only).

Code attribution: baseline-JIT code shows up as the dso `memfd:jdruby-baseline (deleted)`.
LLVM-tier code is anonymous memory (`[unknown]`), because JDRuby writes no
`/tmp/perf-<pid>.map`. `JDRUBY_PROF=1` (crates/jdruby/src/prof.rs) is the built-in sampler
that knows the names of the JIT functions. The release profile has `panic=abort` and no
frame pointers, so `perf --call-graph dwarf` unwinds only one frame. For call graphs, build
your own slot with `RUSTFLAGS="-C force-frame-pointers=yes"` (`~/perf1/bin/jdruby` is such
a build).

Experiments: `tools/perf1_exp.sh <reps> name=ENV...` runs boot, test and server, in
order, for each configuration (`cruby=` and `yjit=` select CRuby).

Box load: the box is shared (load 8-20 on 32 CPUs). Interleave configurations, repeat
them, and compare the `load` column.
