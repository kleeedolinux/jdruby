# Rails benchmark harness (bench/rails)

Measures JDRuby against CRuby 4.0.9 (with or without YJIT) on the small real Rails app that
`tools/gem_rails_app.sh` builds (scaffolds Author + Post, mailer, job, sqlite, propshaft).
It runs on the AWS box only. Results so far: `findings-2026-12-15.md`.

## Files
- `setup.sh jd|cruby [W]`: builds the app once per implementation. It runs
  `tools/gem_rails_app.sh` unchanged (rails new, bundle install, generators, db:migrate,
  test, server smoke) with `W=~/perf1/apps/<impl>`, so you get the same app and the same
  load client (`$W/logs/load.rb`) as the cmp1 numbers. The setup must end with
  `fails: 0`. JDRuby sometimes crashes in `bundle install` or a generator (the open
  SEGV); if that happens, run it again.
- `run.sh jd|cruby boot|server|test [...]`: the measurements (see below).
- `perf1_stop.rb`: `run.sh` copies it into `config/initializers/` for server runs. It lets
  the harness take `GC.stat` snapshots and stop the server cleanly through a control
  directory. Signals are not an option on JDRuby: SIGINT/SIGTERM kill the process with the
  default action, so the `JDRUBY_*_STATS` exit reports would be lost.
- `buckets.py jd|cruby [top]`: groups a `perf report` symbol list into cause buckets and
  prints the top-N symbols.

## Running (on the box; copy the files to ~/perf1/bench/rails first)
```
B="bash tools/boxsh_noext.sh main"
for f in setup.sh run.sh perf1_stop.rb buckets.py; do $B "mkdir -p ~/perf1/bench/rails; cat > ~/perf1/bench/rails/$f" < bench/rails/$f; done
$B 'cd ~/perf1 && bash bench/rails/setup.sh jd && bash bench/rails/setup.sh cruby'      # once
$B 'cd ~/perf1 && bash bench/rails/run.sh jd boot 3'            # rails runner 1, 3 times
$B 'cd ~/perf1 && bash bench/rails/run.sh jd test'              # rails test
$B 'cd ~/perf1 && bash bench/rails/run.sh jd server 20 20'      # 20 s warm-up, then 20 s measured
$B 'cd ~/perf1 && YJIT=1 bash bench/rails/run.sh cruby server 20 20'
```
Each run prints `result ...` lines: wall time, peak RSS (VmHWM of the process tree),
req/s, server RSS before the load / after the warm-up / peak / at the end, and the box
load average. A server run also prints `gcstat window ...`, the `GC.stat` delta over the
measured window: GC count, GC time, allocated objects per request and per second, and
`ObjectSpace.count_objects` at the end.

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
