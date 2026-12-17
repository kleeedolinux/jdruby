# ADR 0008: request CPU outside the collector: measured attribution and the call path

Status: partly implemented by cpx (2026-12-16). Each mechanism says whether
it is in the tree, its switch and its measured effect. The goal (non-GC CPU
per Rails request below CRuby+YJIT's) is **not reached**; the open part is
listed at the end.

## Context: how it is measured

`bench/cpx_fixed.sh <tag> jd|yjit|cruby <binary> [VAR=val]` starts the Rails
8.1 scoreboard app, sends 1000 warm-up requests and then 1000 measured
requests in a fixed order on one connection (same database state every run)
and reads the server's **user instructions per request** from `perf stat`.
Instructions do not depend on the load of the box, so this needs no quiet
lane. A run lands either in a low mode (repeatable to about 0.4%) or 3 to
12 M above it; the cause of the high mode is not known (not ASLR, not the
number of collections, not allocation volume). Comparisons below use the
minimum of 3 runs with `JDRUBY_JIT_SYNC=1`. Cycles (and so req/s) are only
compared on the quiet lane (`bench/cpx_ab.sh`, `bench/cpx_stat.sh`).

Tree of 2026-12-16 17:20 box time (binary b0):

| | user instr/request | kernel instr/request |
|---|---|---|
| JDRuby | 58.3 M | 4.3 M |
| CRuby 4.0.9 + YJIT | 39.8 M | 2.3 M |
| CRuby 4.0.9 | 63.2 M | |

Per endpoint (300 requests each, JDRuby / YJIT, M instr): index 11.6 / 7.9,
JSON 8.9 / 6.8, new 12.0 / 6.8, POST 25.0 / 21.0.

Quiet-lane hardware counters (`bench/cpx_stat.sh`): IPC 1.56 vs YJIT 1.83;
per request iTLB misses 88k vs 10.7k, branch misses 350k vs 110k.

Where the instructions go (`bench/cpx_iprof.sh` + `bench/cpx_incl.py`,
inclusive shares of user instructions):

| what | share |
|---|---|
| builtins called from tier-2 code through `builtin_fast_tramp` | 34% (+3.7% from tier 1) |
| tier-2 code itself (self) | 14% |
| `jd_rt_send` (sites off the direct call: block pass, keywords, splat, megamorphic) | 8.6% |
| `jd_rt_super` | 3.8% |
| `jd_rt_op_aref` | 3.8% |
| `jd_rt_bind_args` | 2.5% |
| `stack_proc_make` | 1.8% |
| Rust-heap allocator (all callers) | about 9% |

By tier: tier 2 75-82%, tier 1 10-16%, tier 0 2-3%. Lower JIT thresholds do
not reduce instructions per request.

Events per request (stats build, `JDRUBY_CPX_STATS_BUILD=1 cargo build`,
then `CPX_STATS=1 bash bench/cpx_fixed.sh ...`): 41.5k builtin calls from
compiled code, 8.5k builtins and 12.3k Ruby methods invoked from Rust, 10.7k
proc calls, 6.7k frame-allocated block handlers, 5.5k `super`, 7.9k
dispatches from Rust without a call cache, 2.4k sends with `&blk`, 0.6k
sends with keywords, 18.4k objects allocated. The most called builtins per
request: `Module#===` 3213, `String#to_s` 1799, `Hash#fetch` 1754,
`String#<<` 1498, `Kernel#is_a?` 1377, `Hash#key?` 1377, `Kernel#class`
1338, `Class#new` 1237, `Kernel#block_given?` 1218, `Hash#delete` 1107,
`Symbol#===` 1036, `String#empty?` 1015, `Array#each` 1013, `Proc#call` 997,
`Regexp#match?` 853, `Kernel#dup` 840, `Thread.current` 739.

Instructions per operation, tier 2 / YJIT / CRuby interpreter
(`bench/cpx_calls.sh`; `bench/cpx_where.sh` breaks one down by symbol):
`m(x)` 80 / 16 / 203; `s.frozen?` 184 / 34 / 101; `m(x, k: 1)` 1286 / 18 /
443; keyword method called without keywords 516 / 17; optional argument
232 / 58; `*rest` 613 / 32; yield to a literal block 545 / 105; `super`
520 / 100; `send` 546 / 79; splat 797 / 157; `is_a?` 221 / 25;
`respond_to?` 313 / 24; `String#size` 259 / 57; `dup` 1088 / 399;
`"a#{s}b"` 921 / 43; `match?(/re/)` 2205 / 790; `[i, i]` 101 / 12.

So there is no single hot spot. The gap is spread over (1) the fixed cost of
every call that leaves tier-2 code, (2) builtins that do more work than
CRuby's C functions for the same result, and (3) the machine-level cost of
8 MB of text on 4 KiB pages plus scattered JIT code.

## Decisions (in the tree, default on)

### 1. `in_rust` compares before it truncates (`vm.rs`)

Most builtins push no temporary root. `in_rust` now calls
`RootList::truncate` only when the length changed. No switch (same
behaviour). Part of the -3.7% below.

### 2. Rust-to-Ruby calls install promoted code (`call.rs invoke`)

`invoke`'s `Compiled` arm called `m.func`, which for a method promoted to
tier 2 stays the interpreter trampoline until a compiled call site refills
its cache. It now asks `direct_fn` (the same lazy install as a cache fill).
Switch: `JDRUBY_INVOKE_INSTALL=0`.

### 3. `super` without the generic path (`call.rs super_fast`, `entry.rs jd_rt_super`)

A `super` without splat, block pass or keywords, with refinements unused,
takes the cached next method and goes straight to `invoke`. 520 -> 393
instructions per `super`. Switch: `JDRUBY_SUPER_FAST=0`.

Decisions 1-3 together: 58.3 -> 56.6 M instructions per request (-3.7%, low
mode, fixed load).

### 4. Leaf builtins (`call.rs leaf_init` and the `leaf*_tramp` functions)

14.7k of the 41.5k builtin calls of a request go to builtins that only read
their receiver: `Module#===`, `is_a?`/`kind_of?`/`instance_of?`, `class`,
`nil?`, `frozen?`, `block_given?`, `equal?`, `!`, String `to_s`/`to_str`/
`empty?`/`length`/`size`/`bytesize`, `Symbol#===`/`to_sym`, `Integer#===`
(fixnums)/`to_i`, Array and Hash `empty?`/`length`/`size`, `Thread.current`.
`leaf_init` (end of core boot, `vm.rs`) stores a trampoline in `RMe::ic[0]`
of these entries (the field is otherwise used by attribute entries only) and
`direct_fn` publishes it in call caches instead of `builtin_fast_tramp`. The
trampoline checks `th.kw`, the argument count, the argument kind where the
builtin would raise (class/module for `is_a?`, fixnums for `Integer#===`)
and c_call tracing; anything else goes to `builtin_fast_tramp`. The hit path
pushes no frame and does not switch rooting. The rule for adding a builtin
is in the comment above `leaf_ok`: for the arguments let through it must not
raise, call Ruby, look at the frame chain, use its block or allocate more
than its result. A redefinition creates a new method entry without the mark.
Switch: `JDRUBY_LEAF=0`. Measured: `is_a?` 221 -> 114 instructions; fixed
load, low mode, 56.6 -> 55.5 M instructions per request. Lane A/B, same
binary, 3 interleaved rounds, req/s: on 59.4 / 59.8 / 61.1, off
(`JDRUBY_LEAF=0`) 59.4 / 58.6 / 57.5 (YJIT in the same rounds 60.8 / 63.2 /
62.8): about +2.7% on average, the first round a tie.

### 5. The executable's text on 2 MB pages (`cpx.rs huge_text`)

60% of the instruction-TLB misses of the server are in the binary's own
8 MB of text (`perf record -e iTLB-load-misses:u`; 28% tier-2 code, 7%
baseline code). The kernel on the box has no file THP. After
`JDRUBY_HUGE_TEXT` (default 64) tier-2 installs, i.e. only in long-running
processes, `huge_text` copies the 2 MB-aligned interior of the text mapping
to anonymous memory with `MADV_HUGEPAGE` and moves it over the original
addresses with one `mremap` (same bytes, same addresses). Off under
`JDRUBY_PERFMAP` (perf resolves symbols through the file mapping) and with
`JDRUBY_HUGE_TEXT=0`; any failure leaves the file mapping in place. Checked
with strace (madvise + mremap succeed). Cost: the moved part (about 6 MB)
becomes private memory of the process. Effect on cycles: fixed-load cycle
counts off the lane were not conclusive (61.3 vs 67.4 and 61.3 vs 56.7 M
cycles per request in two pairs). Lane A/B, same binary, 3 interleaved
rounds, req/s: on 59.4 / 59.8 / 61.1, off (`JDRUBY_HUGE_TEXT=0`) 58.4 /
59.6 / 58.3: about +2% on average, one round a tie; peak RSS 278-292 MB on
vs 282-284 MB off. Three rounds do not separate a 2% effect from lane
noise with confidence; it stays on because the direction is consistent.

## Not done (measured, designed, open)

The remaining gap (about 55 M vs 40 M instructions per request) is spread;
these are the measured pieces, largest first, none started:

1. **Ruby-to-Ruby call from tier-2 code: 80 instructions vs YJIT's 16.** The
   callee prologue writes a 9-field `Frame`, checks the stack, clears
   `th.kw`, checks arity and polls; the caller stages arguments in memory.
   Design: a tier-2-to-tier-2 entry per function that takes arguments in
   registers and writes only the frame fields that are not constant for the
   function (the rest reachable through `meta`), with the generic entry kept
   for every other caller. This is the "tier-2 self time" bucket (14% of
   instructions) and needs `emit.rs` prologue/`direct_call` work.
2. **Keywords: 1286 instructions per `m(x, k: 1)` vs 18; 516 for a keyword
   method called without keywords.** A Hash is built and `bind_args` takes
   the general path (`args.to_vec()`, a names Vec, hash lookups). Owner:
   yj9 (keywords without Hash); the call-path side is a static keyword
   table per call site matched against the callee's table at cache fill.
3. **Block yield: 545 vs 105.** `stack_proc_make` + `fill_proc` (about 200
   instructions, 6.7k per request) rebuild a 152-byte RProc per call, and
   `yield` goes through `yield_frame` -> `call_proc_full`. Design: fill the
   handler lazily (code, env, self at creation; home/cref/outer block only
   when read) and a direct yield entry for a handler made by tier-2 code.
4. **Builtins that do more work than CRuby's:** `Regexp#match?` 2205 vs 790
   (onig allocations per search), `dup` 1088 vs 399, `"a#{s}b"` 921 vs 43,
   `Dir.glob` brace expansion, `String#sub`. About 9% of instructions are
   the Rust-heap allocator, mostly from these.
5. **Sends that leave the direct path:** 2.4k per request with `&blk` (nil
   or a Proc in all but a few cases), 0.6k with keywords, 0.5k with splat:
   all go through `jd_rt_send` -> `send_flags` -> `dispatch` -> `invoke`.
   Tier 2 can test "nil or Proc" inline and take the direct call.
6. **Calls from Rust without a call cache:** 7.9k `dispatch` calls per
   request (`call(th, recv, name, ..)` in builtins); 96% hit the global
   method cache but each still pays the generic `invoke`.
7. **Tier 1:** 10-16% of instructions; baseline inline caches cover two
   classes per site and call builtins through the same trampolines.
8. **`super`:** 393 vs 100; needs a per-site cache instead of the global
   super cache.
9. **Machine level:** IPC 1.56 vs 1.83; branch misses 350k vs 110k per
   request; tier-2 code is one mmap per module, scattered (28% of iTLB
   misses): one contiguous 2 MB-aligned arena would fix that part.
10. **Kernel:** 4.3 M vs 2.3 M kernel instructions per request (syscalls
    not attributed).
11. The fixed-load metric is bimodal (low mode or +3..12 M) for a reason not
    found; it limits the resolution of every A/B below about 2%.

## Follow-up (cpx2, 2026-12-16): what landed after the list above

All default on; each has a kill switch. Emit-time switches (`*_DIRECT`,
`BIND_INLINE`) are read by the compiling process and are not part of the JIT
object cache key: an A/B needs one `XDG_CACHE_HOME` per side
(`bench/cpx2_fx.sh` does that, interleaved rounds, one warm run per side).

| # | change | where | switch | instructions per op (same binary, old -> new; YJIT) |
|---|--------|-------|--------|------------------------------------------------------|
| 6 | frame-block handler written field by field (no memset, no `fill_proc`, no cref walk) | `call.rs stack_proc_make` | `JDRUBY_STACK_PROC_LEAN=0` | `m { }` 570 -> 347 (105) together with 7 |
| 7 | direct yield: tier-2 `yield` without splat/keywords calls the block body itself when the block is a compiled Proc | `emit.rs yield_direct`, `entry.rs jd_rt_yield_ret` | `JDRUBY_YIELD_DIRECT=0` (emit) | `Array#each` 768 -> 668 (429) |
| 8 | per-site `super` cache `[class, serial + GC epoch, me, next]`, compiled target called directly | `call.rs super_site`, `entry.rs jd_rt_super_cc` | `JDRUBY_SUPER_SITE=0` | `super` 435 -> 312 (100) |
| 9 | sends with `&blk` (nil or a Proc) take the cached direct call | `emit.rs Inst::Send`, `bp_live` | `JDRUBY_BLOCKPASS_DIRECT=0` (emit) | `m(&b)` with `b.call` 909 -> 813 (488) |
| 10 | inline argument binding for functions with only required/optional positionals and `&blk` (the fast path of `bind_args`, without the call and without linking the frame) | `emit.rs` prologue | `JDRUBY_BIND_INLINE=0` (emit) | `def m(x, y = 2)` 232 -> 107 (58) |
| 11 | writes to a regular file / character device skip the per-write `fcntl` + `getsockopt` | `io.rs Io::write_out`, `sys.rs fd_plain` | `JDRUBY_WRITE_PLAIN=0` | 3 -> 1 syscalls per log line |
| 12 | `Dir.glob`: a run of literal path components costs one stat, brace expansion remembered | `io.rs glob_rec`, `expand_braces` | `JDRUBY_GLOB_RUN=0` | ~160 `statx` per Rails request gone |
| 13 | a builtin yielding to a compiled block takes the plain case of `call_proc_full` inside `yield_` | `call.rs yield_` | `JDRUBY_YIELD_LEAN=0` | `Array#each` (3 elements) 738 -> 636 (429) |

Fixed load (instructions per request, `bench/cpx2_fx.sh`, JIT_SYNC, own JIT
cache per side, 3 interleaved rounds): 6-12 together, old 60.72 / 60.77 /
60.95 M -> new 57.16 / 57.24 / 57.51 M user (-5.8%) and 4.5-4.6 M -> 3.6-3.8 M
kernel. YJIT on the same load: 39.80 M user.

Item 10 of the open list (kernel) is now attributed. Syscalls per request,
JDRuby vs YJIT, before 11/12: 1270 vs 615: `statx` 207/70 (glob walking
every prefix), `fcntl` 154/51 and `getsockopt` 144/2 (every write asked
whether its fd is a blocking stream socket), `fstat` 118/24, `getdents64`
96/48, `prctl` 42/0 (`PR_SET_NAME` twice per green-thread switch,
`sched.rs apply_os_name`: left alone, the name is user visible), `poll` 20/0.

Found, not mine to change:
* Oniguruma copies its match stack to the heap at the end of every
  `match_at` (`onig_sys` `regexec.c` `STACK_SAVE`): malloc + ~5 KB memcpy +
  free per match, ~2.6% of a request's instructions. Needs a patched
  `onig_sys`.
* `args.rs kwflat_names` is a SipHash `HashMap` in a thread local, looked up
  up to three times per keyword call: ~1.0%.

Lane (req/s, `bench/cpx2_ab.sh`, 3 interleaved rounds, binary 213ffac5 =
6-12): new 63.2 / 61.8 / 62.4, the same binary with the seven switches off
59.4 / 60.6 / 59.8, YJIT 62.9 / 63.2 / 62.9, CRuby 43.6 / 43.6 / 42.5.
Binary 966f3079 (6-13): 62.0 / 62.5 / 63.1, with 13 off 62.0 / 62.6 / 61.2,
YJIT 63.6 / 62.6 / 63.6, CRuby 43.2 / 43.0 / 43.2.

Attribution after (57.7 M user instructions per request, same grouping as
above, M per request): call path and argument binding 8.7, tier-2 code 8.2,
other runtime 4.2, Rust-heap allocator 4.1, regexp 3.7, Hash 3.6, other core
library 3.4, collector 3.4, memmove/memcmp 2.5, class/method lookup 2.3,
runtime entries 2.2, Rust std 2.1, String 1.6, interpreter 1.5, LLVM 0.9,
baseline 0.25, rest 1.9.

Still open from the list:
* 1, the tier-2 call sequence. Measured from the cached JIT object
  (`objdump` of a one-call loop): the steady state is about 27 caller + 7
  callee instructions above the empty loop, not 80 (the `cpx_calls` figure
  includes the warm-up tiers). Left in it: argv in memory, class + serial
  compare, stack check, `th.kw` store, two line-number stores, UNDEF check.
  The ahead-of-time path (`--dump-llvm`) inlines a trivial callee but still
  builds and tears down its `Frame` because of the callee's poll.
* 6, 7, 9 not started.
* 11: the fixed-load metric has a low mode (53.3 M instead of 57-58 M), seen
  3 times in 14 runs with address randomisation and 0 times in the runs
  with `CPX_NOASLR=1`; which address-dependent structure causes it is not
  known. (Resolved below: it is not address dependent.)

## Follow-up (cpx3, 2026-12-17)

### The metric: the "high mode" was the compile server

`perf stat -p <server>` inherits to children. The out-of-process LLVM compile
server is a child of the Rails process (comm `exe`); whenever a function
reached its tier-2 threshold inside the measured window, the child's
instructions were added to the request count: in one profiled high run 6.9%
of all samples were in that child, all in `libLLVM`. That is item 11 above
(and the "low mode / +3..12 M" of the Context section).
`bench/cpx3_fixed.sh` is `cpx_fixed.sh` with `perf stat --no-inherit`
(`CPX_INHERIT=1` restores the old count); three runs of one binary now agree
to about 0.5% (48.03 / 48.41 / 48.59 M). `bench/cpx3_fx.sh` (A/B) and
`bench/cpx3_prof.sh` (profile + `cpx_incl.py` tables) use it.
`bench/cpx3_under.py` splits the samples under one function into self /
child / parent; `bench/cpx3_slow.py` says through which builtin tier-1 and
tier-0 code is entered.

### What landed (default on)

| change | where | switch | share of a request before |
|---|---|---|---|
| `Dir.glob` memo: the result of a pattern is reused while every directory the scan listed has the same (dev, ino, mode, mtime, ctime) and every stat question it asked has the same answer. Stored only when all those directories changed at least 2 s before the scan (coarse file-system timestamps) and every recorded path is absolute; never for embedded (vfs) paths; last 32 patterns per OS thread | `crates/jdruby-core/src/io.rs` (`GlobDep`, `glob`, `glob_scan`) | `JDRUBY_GLOB_MEMO=0` | 3.6% user + about 0.6 M kernel instructions (Rails' file watcher globs the app tree on every request in development) |
| Oniguruma no longer copies its match stack to the heap at the end of every search (malloc + 5 KB memcpy + free); an alloca'd stack that did not grow is alloca'd again by the next `match_at` | `vendor/onig_sys/oniguruma/src/regexec.c` `STACK_SAVE` (`vendor/onig_sys` = onig_sys 69.9.3 from crates.io without docs/tests/build-system files, wired by `[patch.crates-io]` in the root `Cargo.toml`) | `JDRUBY_ONIG_STACK_SAVE=1` restores upstream | about 2.3% (every `match?`, `sub`, `gsub`, `=~`) |
| `kwflat_names` has a 64-entry direct-mapped per-thread cache in front of its SipHash map; `is_kwflat` asks once; `bind_args` reads the callee's keyword names in place | `crates/jdruby-runtime/src/args.rs` | `JDRUBY_KWFLAT_CACHE=0` | 1.0-1.4% |
| `Time#subsec` / `#to_r` build the Rational directly (was a Ruby call to `Kernel#Rational` and BigInt gcd per log line); strftime's zero-padded numeric directives allocate once | `crates/jdruby-core/src/time.rs` (`rational`, `strftime`), `numeric.rs` `rat_small` | `JDRUBY_TIME_RAT=0` (the Rational part) | about 0.5% |

Fixed load, same binary, 3 interleaved rounds, old = the first three switches
off (measured before `--no-inherit`, low-mode runs on both sides): user
49.14 / 48.77 / 49.08 M vs 51.89 / 51.77 / 51.83 M instructions per request
(-5.4%); kernel 2.86 / 2.64 / 2.81 vs 3.47 / 3.29 / 3.36 M. With the Time
change, `--no-inherit`: 48.03 / 48.41 / 48.59 M; CRuby + YJIT 39.81 M.

Lane (req/s, `bench/cpx3_ab.sh`, 3 interleaved rounds, binary f1169632, old =
the four switches off): new 71.4 / 68.4 / 68.6, old 64.8 / 66.1 / 60.6, YJIT
62.2 / 63.2 / 62.3, CRuby 43.8 / 42.6 / 43.8. Peak RSS new 232-256 MB, old
250-259, YJIT 188-193, CRuby 145-147.

Final binary 2da3ede8 (all of the above and the encoding-check reorder
below), fixed load with `--no-inherit`, old = the four switches off: user
47.81 / 47.97 / 47.80 M vs 51.27 / 51.29 / 51.18 M (-6.6%), kernel 2.58-2.81 vs
3.31-3.37 M.

Also: `enc_match_check` (`regexp.rs`) takes the same decisions in an order
that scans the subject for non-ASCII bytes only for a fixed-encoding regexp
(a US-ASCII literal against a UTF-8 String scanned it on every match).

The "WRONG" cells of `tools/bench.py` are not runtime bugs: `bench.py` walks
all of `bench/` and compares each script's output with CRuby's, and the
worker measurement scripts there (`al1_*`, `al3_*`, `yj8_allocs_per_op.rb`,
`ax1_split.rb`) print allocation counts or timings, which differ between
implementations by design (four of them differ between CRuby and CRuby +
YJIT too).

### Measured, not changed

* Tier-2 call threshold (`JDRUBY_JIT_CALLS`, default 10000): 47.99 M at
  10000, 47.93 M at 3000, 47.45 M at 1000 (+50 MB RSS). 15% of the samples are
  in tier-1 code and 3% in tier 0 after 1000 warm-up requests, entered
  through `yield` (3.6%), `send` / `public_send` (4.6%), `super` (1.9%),
  `catch`, `Proc#call`, `Hash#fetch` blocks; promoting them earlier buys
  almost nothing, so tier-2 code is not much cheaper than baseline code for
  this call-heavy work.
* Generic dispatch from Rust (no call-site cache): `dispatch` + `invoke` +
  `find_method` are 5.1% of user instructions (self). Callers by inclusive
  share: baseline sends 9.0%, `Kernel#send` 5.1%, `jd_rt_op_aref` 1.6%,
  `send_splat_lead` 1.3%, `jd_rt_op_eq` 1.1%. Operators (`[]`, `[]=`, `<<`,
  `==`, arithmetic) on receivers that are not plain Array/Hash/Integer/String
  go through `op_call` -> `dispatch` with a null cache; a call cache per
  operator site in `emit.rs` (the `Inst::Send` operator arms) is the open
  design for that part.
* Rails' backtrace cleaner (per SQL query in development: `sub` with the gems
  regexp 2.3%, the silencers' `match?` 1.6%, `Thread.each_caller_location`
  about 0.7%) and `String#blank?` (`match?` 1.8%) are regexp work that CRuby
  does too; after the `STACK_SAVE` change the rest is `match_at` itself.
* `JDRUBY_MEM_STATS=1 JDRUBY_TIERSTATS=n` does not print the tier report
  when the Rails server exits on SIGTERM (the report stops after the
  `JDMEM classes` line; it prints for a plain script): not investigated.

## Rails server build (2026-12-17)

The baseline is the working tree at the start of this round, including
the pending compat12 changes on top of 1dd1bec. The new runtime checks a
call site's cache before the thread table and reuses compiled entries on
eligible hits. LLVM caches custom indexing methods at their call sites and
binds omitted optional keywords inline. The collector rechecks parked
stacks, including after a prescan. See [the GC results](../../bench/gc/README.md#parked-roots-and-barrier-failures-2026-12-17).

The server build also uses the dist profile (fat LTO) with Rust PGO.
Training runs the generated app's 19 tests and 1,200 in-process requests
to the author index, new author form, JSON index and health check. The
measured workload creates and reads posts over HTTP. Both use the same
Rails app, so the gain may differ for another app. Only the instrumented
executable links LLVM eagerly. A fresh profile directory keeps previous
counters and Cargo's cached profile-use build out of the comparison.

On the prepared Linux benchmark host (EC2 c7i.8xlarge, Rust 1.100.0,
LLVM 18 for the JIT, llvm-profdata matching rustc), save a baseline binary
before changing the source, then run from the repository root:

```sh
export LLVM_SYS_181_PREFIX=/usr/lib/llvm-18
T=$(realpath -m "${CARGO_TARGET_DIR:-target}")
bash tools/pgo.sh "$T/server" bash bench/rails/train.sh
bash bench/rails/compare.sh "$T/score" before="$T/before" server="$T/server" yjit cruby
```

The scripts use the [Rails fixtures](../../bench/rails/README.md) and
`tools/quiet.sh` on four reserved physical cores. Each variant has a
private app copy and cache. Round zero primes the caches. The three
recorded rounds rotate the starting variant. Each run restores the empty
migrated SQLite database and starts a fresh Rails 8.1 development server.
Six local keep-alive clients run for 20 s of warm-up and 20 s of
measurement, with four GETs per POST. The client checks for HTTP 200 and
302 respectively. All 32 warm-up and load logs, including round zero,
reported zero bad responses. RSS is the server process high-water mark
from /proc, KiB divided by 1,024.

| Build (SHA-256 prefix for JDRuby) | Requests/s in order | Median | Peak RSS, MiB |
|---|---|---:|---|
| Previous release b4d4579d | 68.3 / 68.2 / 66.4 | 68.2 | 227 / 225 / 234 |
| Server PGO 01e88e27 | 72.8 / 74.8 / 73.0 | 73.0 | 237 / 248 / 233 |
| CRuby 4.0.9 + YJIT | 65.4 / 65.8 / 64.0 | 65.4 | 198 / 197 / 199 |
| CRuby 4.0.9 | 44.4 / 44.0 / 44.4 | 44.4 | 152 / 152 / 151 |

The combined median gain is 7.0%. In a separate release-only comparison
the previous build did 69.2 / 67.8 / 68.4 and the updated release build
(cc25a3a0) did 69.0 / 69.6 / 69.2. The difference is small enough that
three runs cannot reliably separate it from noise.

With `bench/cpx5_fixed.sh`, JIT_SYNC=1, a separate XDG cache per build,
1,000 warm-up requests and 1,000 measured requests, user instructions per
request in millions were 46.820 / 46.723 / 46.607 before, 46.308 / 45.965 /
46.012 for the updated release and 42.118 / 42.526 / 42.247 for server PGO.
The latter is a 9.6% reduction in the median. These counters include GC.
