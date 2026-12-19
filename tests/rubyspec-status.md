# ruby/spec status

## December 18, 2026 (compat13)

On Linux x86-64, the selected language, core and library directories ran
in 3,689 separate processes. All files produced a successful summary.
The runner used eight workers, a 120-second timeout per file, `-O0` and
`JDRUBY_RE_CACHE=0`. No tag filters were applied. The specs' own platform,
version and feature guards still apply.

| Selection | Files | Examples passed / run by JDRuby | Passed / historical reference |
|---|---:|---:|---:|
| Language and selected core | 1,241 | 18,374 / 18,374 | 18,374 / 18,374 |
| Remaining core and selected library | 2,448 | 14,493 / 14,493 | 14,250 / 14,250 |
| Combined | 3,689 | 32,867 / 32,867 | 32,624 / 32,624 |

The historical score caps each file at the number of examples that
passed on the reference machine. A missing dependency in the reference
build can lower this cap. For example, the local CRuby 4.0.9 used by the
runner lacks OpenSSL and Psych. The third column counts the examples
that actually ran on JDRuby. A perfect score here covers these selections
on this platform. Other Ruby programs, native extensions, execution tiers
and application test suites require their own checks. See the
[gem suite results](gems-status.md), [Ractor implementation](../docs/ractors.md)
and [GC behavior](../docs/jdgc.md).

The source checkouts were
[ruby/spec at 0260823](https://github.com/ruby/spec/tree/0260823021feefce01cc18619f3e71825dd55219)
and [mspec at 521207f](https://github.com/ruby/mspec/tree/521207f313abfaffd56dca274475c56012f90221).
Use `tools/compat6_spec.sh` with a frozen binary, its matching `lib`,
`jdruby-ext`, `tools` and the two reference JSON files on the benchmark
host. The runner passes `RUBY_EXE` and `RUBY_FLAGS` to subprocess fixtures.
The commands below describe the directory selections and reference data.

### Checks outside ruby/spec

The Linux release binary used for the compatibility checks has SHA-256
`5fdffc364b93d537433359496242aa9f037d4960808fc4d223cf02651706b17c`.
The [Rails and GC benchmarks](../docs/jdgc.md) use separate profile-guided
builds. These results count different kinds of checks and are kept separate.

| Check | Result |
|---|---|
| Ruby 4.0.9 bootstrap tests for GC, finalizers, threads, fibers and instructions | 452 passed on JDRuby and on CRuby |
| Ruby 4.0.9 Ractor bootstrap tests | 154 passed on each runtime |
| C API extensions and native calls | 19 and 13 passed, both normally and with the three GC checks below |
| Linux command line and ahead-of-time compilation | 48 passed |
| Rust workspace libraries excluding JDGC | 92 passed |
| JDGC unit tests | 67 passed in debug and 67 in release |
| Generated Rails 8.1 app | 19 tests, 43 assertions, no failures, errors or skips |
| Repeated Rails app setup and fork with threads | 40 and 100 successful runs, respectively |

The four TLS comparisons (`compat13_io_tls`, `compat6_tls12_idle`,
`tls_loopback`, `tls_negative`) matched the output of the system Ruby
with OpenSSL. These use a separate interpreter because the reference
Ruby 4.0.9 build lacks the extension.

The differential runner [conform.py](../tools/conform.py) compares standard
output after normalizing addresses and checks exit status. Comparing
standard error requires `--stderr`. Inspect the `TOTAL` row or the JSON
report for all results. The `--baseline` option flags regressions among
previously passing files. A matching nonzero status alone does not show
that a program reached its final assertion. For the fork/Ractor regression
we also checked successful exits and identical complete output across
60 runs of each interpreter.

The two suites matched CRuby 4.0.9 on 363 language and 253 standard
library files for each value of `JDRUBY_TIER` (0, 1 and 2). We tested
each tier with the following flags unset and with all three enabled.
That gives 3,696 file comparisons across the six configurations.

```sh
export JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 JDRUBY_GC_CHECK=1
```

Set `JD` and `RUBY` to the absolute paths of the JDRuby and CRuby binaries.

```sh
python3 tools/conform.py --impl "$JD" --ref "$RUBY" --dir tests/lang \
  --baseline tests/baseline.json --jobs 5 --timeout 180
python3 tools/conform.py --impl "$JD" --ref "$RUBY" --dir tests/stdlib \
  --jobs 5 --timeout 180
```

## Earlier measurements

Measured 2026-12-15 on the box (maria-cpu), ruby/spec and mspec `master` shallow
clones in `~/jdruby/ext/{spec,mspec}`. Every spec file runs in its own process
(`mspec-run <file>`), per-file timeout 120 s, 12 in parallel, no tags (every spec
runs; nothing is excluded). "ref" is the reference interpreter
`~/jdruby/ref/bin/ruby` (Ruby 4.0); its passing examples are the 100% line.
"passed" = examples - failures - errors of the jdruby run of the same file,
capped at the reference count; a file that crashes, times out or does not load
counts 0.

jdruby runs at `-O0`. Since round 8 the default tier runs cold code in the HIR
interpreter (cg6, ADR-0002): a spec file takes well under a second (round 8: the
1241 files of the main set in ~1 min, was ~17 min).

## Commands

```
# on the box, from a slot checkout
B=$(bash tools/rubyspec_stage.sh r8)          # snapshot build + lib into ~/jdruby/spec-runs/stage-r8
cd ~/jdruby/spec-runs
S="language core/kernel core/basicobject core/module core/class core/integer core/float core/numeric core/string core/symbol core/array core/hash core/range core/enumerable core/enumerator core/proc core/method core/exception core/comparable core/struct core/nil core/true core/false core/regexp core/matchdata"
python3 rubyspec.py -j12 --timeout 60 --out ref.json $S                        # reference
python3 rubyspec.py --impl "$B -O0" --ref ref.json --baseline jd7.json -j12 --timeout 120 --out jd8.json --list $S
python3 rubyspec.py --report jd8.json --ref ref.json                           # table again
# widened set (all other core/ dirs + library/): W = contents of spec-runs/wide.txt
python3 rubyspec.py -j12 --timeout 60 --out refw.json $W
python3 rubyspec.py --impl "$B -O0" --ref refw.json -j12 --timeout 120 --out jdw8.json --list $W
```

`tools/boxsh_noext.sh <slot> '<cmd>'` runs a command in the slot WITHOUT re-extracting
the checkout (safe while a build or run of that slot is in progress).
(`core/object` does not exist in current ruby/spec; Object specs live in core/kernel.)

## Reference

All 1241 files of the main set load and pass under the reference: 18374 examples,
0 failures, 0 errors. Specs guarded out for 4.0 / linux by `ruby_version_is` /
`platform_is` are not run by either side and not counted.

## compat11 round (2026-12-17: c11a..c11d = ~/compat11w/bin0..bin3, c11f4 = ~/compat11w/bin4 final, md5 c4026768)

Same tools as compat10 (copies: `tools/compat11_hist.py`, `tools/compat11_spec1.sh`,
`tools/compat11_cmp.sh`); `python3 tools/compat11_causes.py <jd.json> <ref.json> [prefix]` lists
every file with a gap and its failure causes. Final run: `tools/compat11_final.sh 4`.

| set | CRuby | compat10 c10f5 (bin5) | compat11 c11a (tree at start) | compat11 c11f4 (bin4) |
|---|---|---|---|---|
| main (1241 files) | 18374 | 18011 (98.0%) | 18023 (98.1%) | 18109 (98.6%) |
| widened (2448 files) | 14250 | 13545 (95.1%) | 13548 (95.1%) | 13629 (95.6%) |

Fixed (tests/lang/compat11_*.rb and tests/stdlib/compat11_*.rb, equal to CRuby at tiers 0/2):
Enumerator::Lazy multi-value yields (map/take_while/drop_while/filter_map, Lazy#each), force
args, drop size, eager; ArithmeticSequence inspect/hash/allocate; with_index/with_object/
minmax_by sizes; Kernel#Array, clone(freeze:), public_method, __method__/__callee__ through
send/eval, singleton_class of fstrings, Process.exit!/abort; Module hooks method_removed/
method_undefined, class_variables(false), module_eval arity, public_instance_method,
included_modules, append_features frozen; Hash assoc/initialize/new kw/rehash/fetch warn/
to_h; Array assoc/rassoc/delete/fetch/pop/shift; Range eql?/inspect/last; Proc.allocate;
Regexp.last_match args, aliases (Regexp.escape, Float#quo, nil/false#^); MatchData names/
named_captures(symbolize_names:); String UTF-8 invalid-sequence lengths, ord, index $~,
casecmp? folding, partition/rpartition, allocate/force_encoding("internal"), unpack offset,
Emacs-Mule and GBK/Big5/GB18030 validity + scrub/encode replace; Symbol#inspect of ASCII
symbols; to_set(klass); self[k] op= v with private []/[]= (lowering + interp); __dir__ for -e;
Coverage.result stop/clear; Time exact offsets, deconstruct_keys, +/- via #to_r, <=>,
US-ASCII to_s/inspect/zone; ObjectSpace.trace_object_allocations (Class#new objects);
Marshal.dump depth limit and port checks; Thread.ignore_deadlock/allocate/fetch; IO.try_convert.

Open (main): core/kernel 38 (eval/binding/lambda literal-block, require/load paths),
core/string 22 (encoding compatibility errors), core/enumerator 20 (next_values/peek_values
need unpacked args, Product/Chain details), core/module 20 (autoload threads, prepend chains,
private/public toggle inside eval), core/regexp 14 (Onigmo error messages, timeouts),
language singleton_class hierarchy of metaclasses, defined?/yield in eval. Widened: Coverage
branches/methods modes and CRuby's line-event set (80), Time zone objects and sub-second
Rational offsets (54), IO (48), Thread (39).

## compat10 round (2026-12-17: c10a..c10d = ~/compat10w/bin1..bin4, c10f5 = ~/compat10w/bin5 final, md5 15664fdf)

Gap histogram per directory (CRuby passed - JDRuby passed): `python3 tools/compat10_hist.py
<jd.json> <ref.json> [N] [depth]`; per-file jd/cr comparison of any spec dirs with the slot
binary: `bash tools/compat10_cmp.sh <dirs or files>`; failure headlines: `tools/compat10_spec1.sh`.

| set | CRuby | compat9 c9f4 (bin4) | compat10 c10f5 (bin5) |
|---|---|---|---|
| main (1241 files) | 18374 | 17988 (97.9%) | 18011 (98.0%) |
| widened (2448 files) | 14250 | 13098 (91.9%) | 13545 (95.1%) |

Fixed this round (each with a tests/stdlib or tests/lang compat10_* file equal to CRuby at
tiers 0 and 2): library/socket (lib/jdruby/socket_so.rb: rsock argument conversion, Addrinfo
pfamily/marshal format, EOF nil, buffer encodings, shutdown/setsockopt/Option checks,
Socket::Constants, pair with a block, Fiber-scheduler address_resolve, interruptible send),
IO#wait_writable now interruptible (wait_fd_th), errno 95 = Errno::ENOTSUP, StringIO line
reading (external encoding, char-safe limit, $/, #to_int), print/open/seek/truncate/getch,
Zlib::Inflate stream end + chunks, Etc SC_*, module Ruby, ENV conversions, Set aliases and
argument checks, Thread locals keys/frozen, Thread#name=/priority=, Process::Sys/getsid/uid=,
Process::Status.wait (was a 120 s timeout), Queue/SizedQueue arguments, Data/Struct recursion,
Data.define on subclasses, Struct#dig/each_pair/values_at, File.lutime, File::Stat *_real? and
rdev_major/minor, IO line-argument arity/#to_int, sysread/readpartial buffers, Mutex#sleep,
Kernel#readline/readlines, String justify encodings/delete_prefix/reverse!/ascii_only?,
break/next/redo outside loops in a def or class body = SyntaxError (jdruby-lower lib.rs
invalid_jumps, also with lazy def lowering), Regexp::TimeoutError (class only).

In the tree after bin5 (spot-checked with tools/compat10_cmp.sh and the compat10_* tests, not
in c10f5): Kernel#=~ removed, Kernel#then/yield_self sized Enumerator, system(exception:)
check, define_singleton_method on a frozen object, Struct#hash of recursive structs, warnings
for deprecated constants reached through a subclass, Thread#to_s with the block's file:line.

Largest remaining gaps (c10f5): main core/kernel 58, core/string ~35, core/enumerator 36,
core/module 28; widened library/coverage 91, core/time 90, core/io ~55, library/objectspace 36,
core/thread ~40, core/file ~25, core/dir 25, core/fiber 24.

## compat9 round (2026-12-17: c9f2 = ~/compat9w/bin2, c9f4 = ~/compat9w/bin4 final, md5 e56cb573)

Run by `tools/compat6_spec.sh <frozen dir> <tag>` (`tools/compat9_final.sh 4`).

| set | c8f6 (compat8 final) | c9f2 | **c9f4 (final)** | target |
|---|---|---|---|---|
| main (18374) | 17980 (97.9%) | 17983 | **17988 (97.9%)** | >= 99% (not reached) |
| widened (14250) | 13029 (91.4%) | 13079 | **13098 (91.9%)** | >= 95% (not reached) |

Regression vs c5a baseline (not compat9 code): language/redo_spec 5 -> 4 (`eval("def m;
redo; end")` gives no SyntaxError under lazy def lowering; repro to cg32, chat 26536).
core/string/unpack/l_spec "266 -> 246" is a reference artifact: with lib/rbconfig/sizeof.rb
mspec's C_LONG_SIZE is 64 (it was 32 for jdruby because `[0].pack('l!')` gave 4 bytes, fixed),
the 64-bit branch has 246 examples, CRuby runs 246 today, jdruby passes 246; ref.json's 266
is the 32-bit branch count. core/array/pack/l_spec 236/236 likewise.
core/string/uminus_spec is back to 6/6 (al3's fstring unification, 26370).
Files changed (per-file runs with `tools/compat9_specdir.sh`, each change has a
tests/stdlib/compat9_* or tests/lang/compat9_* case == CRuby):
core/marshal dump_spec 8F/4E -> 3F/3E, load_spec 10F/4E -> 7F/4E; core/process/daemon_spec
25F/2E -> 27/27 (Process.daemon implemented; was NotImplementedError);
core/matchdata/equal_value_spec 1F -> 0;
core/regexp/timeout + union fixed by the binary-source Regexp.new change; library/coverage
100F/5E -> 86F/5E (eval: mode, start_spec 1F -> 0, setup/suspend/resume 1F less each);
library/rbconfig/sizeof_spec 1E -> 5/5; core/array/element_reference 1E -> 0 (float -> long
range); core/matchdata ==/eql?/hash as CRuby.
Still open: library/coverage line events (line_stub 9F, lines 17F: CRuby drops dead code
such as a false `if` arm and void statements at compile time), branches (28F) and methods
(17F) modes (not implemented); core/marshal Random state (jdruby's PRNG is not MT19937),
wrapped C pointer 'd' records, recursion limit; TracePoint#binding of a :return event and
#eval_script; Symbol#to_proc parameters/visibility (runtime call.rs, asked cpx3 26535).

## compat8 round (2026-12-17: c8s3 = ~/compat8w/bin3, c8f5 = bin5, c8f6 = ~/compat8w/bin6 final)

Run by `tools/compat6_spec.sh <frozen dir> <tag>` (`tools/compat8_final.sh 6`).

| set | c7f4 (compat7 final) | c8s3 | c8f5 | **c8f6 (final)** | target |
|---|---|---|---|---|---|
| main (18374) | 17948 (97.7%) | 17948 | 17981 | **17980 (97.9%)** | >= 99% (not reached) |
| widened (14250) | 12847 (90.2%) | 13029 | 13029 | **13029 (91.4%)** | >= 95% (not reached) |

Regressions vs c5a baseline (not compat8 code): core/string/uminus_spec 6 -> 5 on c8f6 only (al3 "lit".freeze lowering, chat 26366), language/redo_spec 5 -> 4 (`eval("def m;
redo; end")` gives no SyntaxError; told cg29), library/rbconfig 12 -> 11 (RUBY_DESCRIPTION
says 4.0.9 while RUBY_VERSION is "4.0.0"; question to main, chat 26301).
Files fixed (per-file runs with `tools/compat8_specdir.sh`, each change has a compat8_* test):
core/io write_spec 8F/2E -> 0, pwrite_spec 10E -> 0, advise_spec 13E -> 0, pread_spec
8F/1E -> 0, readchar_spec 9F -> 0, pipe_spec 12F -> 1F, reopen_spec 11F/4E -> 0, popen_spec
8F -> 0, lineno_spec 5F -> 0, set_encoding_spec 7F/3E -> 1E, set_encoding_by_bom 9F -> 1E,
each_codepoint 10E -> 3F, external_encoding 6F/1E -> 0, internal_encoding 1E -> 0; core/file
dirname/join/basename/extname/split/path/size/umask/zero 0 failures, expand_path 4F/2E ->
3F/2E; core/dir fchdir 6E -> 0, seek 2E -> 0; core/process/spawn 5F/4E -> 1F/2E; core/string
squeeze/to_f/chomp 0 failures, scrub/rstrip/lstrip/delete 1 left, encode 6 -> 2, modulo 3 ->
1E (sprintf_spec likewise), core/string/unpack + core/array/pack 0 failures.
Still open: library/coverage (lines/branches/methods: 100+ examples), core/marshal load 10F/4E
+ dump 8F/4E, core/process/daemon, TracePoint, Symbol#to_proc parameters/visibility (runtime
call.rs), Regexp.union encodings.

## compat7 round (2026-12-16: c7f3 = ~/compat7w/bin3, c7f4 = ~/compat7w/bin4 final)

Run by `tools/compat6_spec.sh <frozen dir> <tag>` (stage = the frozen binary + its lib, `-O0`).

| set | c6d (compat6 bin10) | c7f3 | **c7f4 (final)** | target |
|---|---|---|---|---|---|
| main (18374) | 17929 (97.6%) | 17930 | **17948 (97.7%)** | >= 99% (not reached) |
| widened (14250) | 12706 (89.2%) | 12792 | **12847 (90.2%)** | >= 95% (not reached) |

Files fixed (each one has a compat7_* test; file results on a slot build, ref = 100%):
core/io/inspect_spec + path_spec (IO.new(fd, path:) mode from the fd, closed IO inspect),
core/fiber/storage_spec 30/30, core/dir/element_reference_spec 69/69 (Dir[] keywords,
"." for explicit dot patterns, nul-separated error, pattern encoding), core/dir/glob_spec
104: 6 F left, core/io/puts_spec (redefined #write, recursive arrays), core/kernel/puts_spec,
library/stringio/puts_spec, core/marshal/load_spec 25 -> 14 failing (freeze:/proc on
binary strings and _dump objects, String dedup, encoded Symbols, c/m type checks),
core/marshal/dump_spec 18 -> 12 (Symbol encodings, Time zone/offset ivars, Thread::Queue/
Mutex), core/time/_dump_spec + _load_spec (private), core/string/chilled_string_spec 17/17,
core/kernel/eval_spec (Kernel.eval self), core/array/flatten_spec 34/34, core/kernel/
singleton_methods_spec 85/85, core/module/constants_spec 11/11, core/basicobject (2 of 3),
core/thread/backtrace_locations_spec 18/18 + backtrace_spec 13/13, core/process/setrlimit_spec
40/40 + getrlimit_spec 9/9 (were stubs). Library/coverage, Process.daemon, IO#write encoding
conversion, IO newline conversion: still open.

## compat5 round (2026-12-16: c5a = ~/jdruby/compat5-bin4 final)

Runner: `tools/compat5_final.sh 4 c5a` (gate `tools/compat5_gate.sh`, which exports
`JDRUBY_LIB=$D/lib` and runs on a frozen dir that has `shim/` too, app_flow 80, then
`tools/compat1_spec.sh c5a`). Most-missing files: `python3 tools/compat5_missing.py RUN.json REF.json [prefix] [top]`.

| set | c4h (start) | **c5a (final)** | ref |
|---|---:|---:|---:|
| main | 17904 (97.4%) | **17909 (97.5%)** | 18374 |
| widened | 12487 (87.6%) | **12573 (88.2%)** | 14250 |

Gains: core/binding/implicit_parameter{s,_get,_defined?} 0 -> 35 of 37 (proc_.rs; the last
2 per file are a block without own locals sharing its creator's Env: fixed in the tree by
yj7 after the freeze, proc_.rs implicit_slots), library/socket/addrinfo ipv6_mc_*/sitelocal/
unique_local/v4compat (lib/jdruby/socket_so.rb), core/io reads with Encoding.default_external,
`File.open(encoding: "BOM|...")`. Targets NOT reached: main >= 99% (465 missing in 292 files,
long tail: language/method 7, core/kernel/eval 7, core/string/encode 6, chilled_string 6),
widened >= 95% (1677 missing: core/marshal/load 30, library/coverage branches 28 + lines 21,
core/process/daemon 27, core/time/new 26, core/io read 26 / open 25 / new 21 / for_fd 20).

## compat4 round (2026-12-16: c4b = ~/jdruby/compat4-bin9, c4f = bin13, c4h = bin15 final)

Runner: `tools/compat4_freeze_run.sh N TAG` (frozen binary + lib + tools + tests; gate
`tools/compat4_gate.sh`, campaign output in the frozen dir, then `tools/compat1_spec.sh TAG`).
One file: `tools/compat4_spec1.sh <jd|ref> <spec file>`.

| set | c3f (start) | c4b | c4f | **c4h (final)** | ref |
|---|---:|---:|---:|---:|---:|
| main | 17889 (97.4%) | 17904 | 17904 | **17904 (97.4%)** | 18374 |
| widened | 12410 (87.1%) | 12479 | 12487 | **12487 (87.6%)** | 14250 |

`tools/compat1_cmp.py c3f.json c4h.json` / `c3fw.json c4hw.json`: no file lost examples
(tool totals 17909 -> 17924, 12643 -> 12720). c4f over c4b: core/objectspace/define_finalizer
4 -> 11 (real finalizers), core/time/strftime +1. Gains c4b over c3f:
core/kernel/chomp 0 -> 7 and chop 0 -> 4 (cg27's -n/-p `__jd_loop_methods` in driver.rs),
core/io/set_encoding 20 -> 53, internal_encoding 66 -> 84, external_encoding 42 -> 52 (io.rs
rb_io_ext_int_to_encs), core/mutex/owned 3 -> 4 (Mutex per Fiber), weakmap each/each_key/
each_value/inspect +4, thread/backtrace/location label +1 and path +1, language encoding,
predefined, string, core/kernel/require +1 each. Targets NOT reached: main >= 99% (470
missing, long tail: top files language/predefined 8, core/kernel/eval 8 (lowering: eval in
nested closures, `...` forwarding to super, aliased eval), language/method 7), widened >= 95%
(core/io 300+, library/socket ~105, library/coverage ~99, core/process ~71, core/marshal ~50).

## compat3 round (2026-12-16: c3a = ~/jdruby/compat3-bin6, c3b = bin7, c3c = bin9, c3d = bin10, c3e = bin11, c3f = bin12)

Runner: `tools/compat3_freeze_run.sh N TAG` freezes the slot binary + lib + tools into
~/jdruby/compat3-binN and runs `tools/compat3_gate.sh`, the app_flow crash campaign (from the
frozen tools and lib: a slot re-upload during a campaign made 76 of 80 runs fail on missing
lib files once) and the main + widened sets (`tools/compat1_spec.sh`).

| set | c2e (start) | c3a | c3b | c3c | c3d | c3e | **c3f (final run)** | ref |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| main | 17801 (96.9%) | 17864 (97.2%) | 17866 | 17879 | 17880 | 17889 | **17889 (97.4%, +88)** | 18374 |
| widened | 12388 (86.9%) | 12399 | 12407 | 12407 | 12407 | 12408 | **12410 (87.1%, +22)** | 14250 |

c3f regressions vs the previous best per file: core/objectspace/weakmap/each_spec 2 -> 1 and
inspect (WeakMap rewrite: fixed after c3f, weakmap dir 24/24 on the slot binary) and
core/thread/backtrace/location/path_spec 9 -> 8 (driver.rs argv bug, cg26). Not reached:
main >= 99% (485 missing), widened >= 95%. Fixed after c3f and not in any full run:
refinement-aware super (call.rs), WeakMap each/inspect.

Gate note: tests/stdlib/compat2_fork_trap.rb fails only when the gate runs detached
(setsid/nohup: no controlling terminal); it passes in the foreground (92/92).

Fixes (each with a tests/stdlib or tests/lang compat3_*.rb whose output == CRuby 4.0.9):

| cause | where |
|---|---|
| pack: B/b pad bytes past the string, empty format gives US-ASCII, `buffer:` packs into and returns that String (TypeError for a non-String) ; unpack M soft break `=\r\n`, unpack u stops at `end` | pack.rs; compat3_core_small1/4, compat3_pack_m, compat3_unpack_u |
| Hash#slice keeps compare_by_identity, Hash[identity_hash] drops it, Hash.try_convert / String.try_convert TypeError | hash.rs, string.rs; compat3_core_small1/2/3 |
| grep/grep_v without a block leave `$~`, Regexp#=== on a non-String sets `$~` nil | enumerable.rs, regexp.rs |
| combination/permutation/repeated_* and each_with_object enumerator sizes; Range#count of beginless/endless is Infinity | array.rs, enumerator.rs, range.rs |
| Regexp.escape/quote of ASCII text is US-ASCII | regexp.rs |
| Array#== asks #respond_to?(:to_ary) dynamically; delete_if/reject!/select!/keep_if compact in place and keep the rest when the block raises, tolerate growth | array.rs |
| Integer == Float exact for bignums; Float#% / modulo / remainder, Integer % 0.0 raise ZeroDivisionError (also the operator fast path) ; gcd/lcm TypeError; bignum remainder by 0.0 | numeric.rs, runtime entry.rs arith |
| min/max/min_by/max_by(n<0) ArgumentError; Enumerable#to_h forwards args to #each and checks pairs; Enumerator/Lazy/Chain/Product#initialize on a frozen instance | enumerable.rs, enumerator.rs |
| modulo aliases are real aliases (Float/Integer/Numeric), Lazy#find_all alias of select | numeric.rs, enumerator.rs |
| module_function: singleton copy owned by the singleton class, finds Object's (Kernel's) methods, TypeError on a Class | module.rs |
| Kernel#inspect honours #instance_variables_to_inspect (4.0) | kernel.rs |
| byteslice(len) is nil | string.rs |
| Time sub-nanosecond fraction kept (Rational): subsec, to_r, ==/<=>/eql?, +/-, xmlschema(n>9), %nN (core/time 60 -> 55 F) | time.rs; compat3_time_subnsec |
| C API: every encoding (rb_enc_find_index, rb_enc_from_index, mbmaxlen/minlen, asciicompat, rb_enc_from_encoding) | jdruby-capi string.rs; tests/capi/encs |
| ObjectSpace.memsize_of per kind (CRuby 4.0 slot sizes), GC.stat_heap | lib/objspace.rb, misc.rs; compat3_memsize_of, compat3_gc_stat_heap |
| ObjectSpace::WeakMap weak (WeakRef dies) | weakmap.rs; compat3_weakmap |
| autoload: lexical lookup continues after an autoload that did not define the constant; Module#constants lists registered autoloads; autoload?/const_defined? per thread during an autoload (core/module 45 F + 7 E -> 40 F + 2 E) | runtime entry.rs const_get_lexical, module.rs |
| `$LOADED_FEATURES` gets a file after it ran; circular require is false through the loading table | runtime entry.rs load_feature; compat3_loaded_features_order |
| string class_eval/module_eval/instance_eval see the caller's locals | module.rs, kernel.rs; lang/compat3_class_eval_string_locals |
| ASCII regexp on ISO-8859-*/Windows-125x (byte-wise) and Shift_JIS/EUC-JP subjects (Onigmo SJIS/EUC), gsub on a broken UTF-8 string raises | regexp.rs, string.rs |

| `super` sees the refinements active at the super site (main approved the call.rs claim) | runtime call.rs super_call/super_refined_after; lang/compat3_refine_super_class_new.rb (all tiers) |
| Kernel#gets reads ARGF (files in ARGV), `$<` is ARGF and read-only, ARGF.class is named "ARGF.class" | kernel.rs, io.rs, lib/jdruby/argf.rb; compat3_kernel_gets_argf, compat3_gvar_argf (core/argf + predefined: 24 F + 1 E -> 22 F) |
| String#crypt (crypt(3) via dlopen) | string.rs; compat3_string_crypt (crypt_spec 6/6) |
| Process.clock_gettime unknown unit ArgumentError | misc.rs; compat3_dup_clock_units |
| Time: Float seconds converted exactly (Time.at(1.9).nsec == 899999999), Time#to_r always Rational, Time.at(s, Rational, unit) exact | time.rs; compat3_time_to_r_subarg (core/time 60 -> 53 F) |
| Regexp.union of EUC-JP / Shift_JIS strings | regexp.rs; compat3_regexp_union_enc |
| ruby -n/-p Kernel#chomp/chop/sub/gsub (builtin `__jd_loop_methods`; needs the driver's wrapper to call it: asked cg26, chat 25106) | kernel.rs |

Sent to others: driver.rs bundled-switch parser splits `main.rb` (core/thread/backtrace/
location/path_spec 9 -> 8, cg26, chat 25085); driver.rs raise_syntax_error makes
backtrace_locations nil for eval/require SyntaxErrors (actionpack debug_exceptions 3 F, cg26,
repro tests/stdlib_pending/compat3_eval_syntaxerror_trace.rb, chat 25109); no time slice in
tiers 0/1 for a thread spinning in a block loop (tests/gems/repro/compat3_tight_loop_preempt.rb,
chat 25108); anonymous classes never collected (GC/runtime, tests/stdlib_pending/
compat3_weakref_class.rb, chat 25088); `-n`/`-p` wrapper call (chat 25106).

## compat2 round (2026-12-16: c2a = ~/jdruby/compat2-bin1, c2b = bin2, c2c = bin3)

Runner unchanged (`tools/compat1_spec.sh <tag>` with `SRC_BIN=`); `tools/compat2_freeze_run.sh N TAG`
freezes the slot binary + lib into ~/jdruby/compat2-binN and runs the gate
(`tools/compat2_gate.sh`) then main + widened. Failures grouped by normalised cause:
`python3 tools/compat2_causes.py RUN.json REF.json [top] [-d]` (per cause and per directory).

| set | c1z | c2a | c2b | c2c | ref |
|---|---:|---:|---:|---:|---:|
| main | 17724 (96.5%) | 17782 | 17786 | 17798; c2e (bin5) **17801 (96.9%)** | 18374 |
| widened | 11053 (77.6%) | 11477 | 11909 | 12320; c2e **12388 (86.9%)** | 14250 |
| widened files timing out | 39 | 29 | 3 | 3 | 0 |

(main +54 of c1z->c2a is cg25's non-UTF-8 argv fix, language/magic_comment.)

Fixes (each with a tests/stdlib/compat2_*.rb whose output == CRuby 4.0.9), examples gained
in the widened set (file 0 = it timed out before):

| cause | examples | where |
|---|---:|---|
| net-ftp active mode: `read` on a listening socket waited forever (ENOTCONN now) | +204 (14 files) | core sys.rs read_fd; compat2_socket_recv_thread.rb |
| File.open of a FIFO blocked every green thread | +81 | io.rs sys_open; compat2_fifo_open_copy_stream.rb |
| IO.copy_stream to STDOUT buffered (popen child never answered) | +103 | io.rs s_copy_stream |
| Process.spawn close_others: true ignored | +82 | process.rs child setup; compat2_queue_waiting_limits.rb |
| IO.foreach / StringIO limit 0 looped; StringIO negative limit | +37 +16 +more | io.rs, stringio.rs |
| Queue#num_waiting always 0 (fixtures spin on it), SizedQueue#<< timeout: | +34 +11 | conc.rs |
| Thread.main.status never "sleep" while it blocks | +18 (io/select) | sched.rs sched_main_blocked |
| status of a thread sleeping in a kill's ensure was "aborting" | +44 (alive/status/stop/to_s) | conc.rs t_status_v; compat2_thread_wakeups.rb |
| a Fiber blocking inside a green thread ran a nested driver and never yielded to main | +13 (thread/kill) | fiber.rs coro_park, sched.rs owner_thread; compat2_thread_wakeups.rb |
| Thread#wakeup did not end timed sleep / CV wait; flock blocked the VM; Set#flatten recursion | +4 +5 +9 | conc.rs, io.rs, misc.rs |
| no time slice: spin loops polling another thread / locking a mutex starved it | +5 (thread/list) +4 (mutex/lock) | conc.rs spin_yield, mutex_lock |
| fork: other threads stayed alive in the child (Rails Parallelization); signal dispatcher died in the child | +10 (process/wait) | sched.rs sched_after_fork, misc.rs signals_after_fork; compat2_fork_threads_dead.rb, compat2_fork_trap.rb |
| ARGF.class.new(*paths) arity + ARGF API (readpartial, read_nonblock, pos/seek/rewind, each_byte/codepoint, set_encoding, closing exhausted files) | +~110 (core/argf 152/166) | lib/jdruby/argf.rb; compat2_argf.rb |
| Syslog (syslog gem's C ext) | +73 (19 files) | misc.rs builtin "syslog_ext" + lib/jdruby/syslog_ext.rb; compat2_syslog.rb |
| StringIO::VERSION, set_encoding_by_bom, ungetbyte, each_codepoint, pid, read(n, buf) #to_str | +~80 | stringio.rs; compat2_stringio_more.rb |
| Socket::AncillaryData missing, 206 Socket::Constants missing, Socket.gethostbyname/addr | +~150 | lib/jdruby/socket_so.rb, socket.rs; compat2_socket_ancdata.rb |
| Fiber scheduler interface (set_scheduler/scheduler/current_scheduler/schedule/blocking, kernel_sleep, block/unblock for Queue/Mutex/Thread#join, io_wait for fd waits, close at exit) | +~60 so far | conc.rs, kernel.rs, sched.rs hooks; compat2_fiber_scheduler.rb |
| Fiber#kill, Fiber#transfer missing | +11, +14 | conc.rs; compat2_thread_wakeups.rb, compat2_fiber_transfer.rb |
| String casemap on invalid bytes; Shift_JIS/EUC valid_encoding? | +2 main | string.rs; compat2_casemap_sjis_valid.rb |

Open: core/thread/backtrace/location/path_spec 9 -> 8, first seen in c2a (cause not
investigated). Counts marked ~ are per-directory reruns of the slot binary, not full-run diffs. Main-set 99% not reached: the
576 missing examples are spread over ~330 files (top: module/autoload 17, predefined 9,
kernel/eval 9, kernel/chomp+chop 13).

## compat1 round (2026-12-15/16: c1a = shared tree at start, c1z = ~/jdruby/compat1-bin5)

Runner: `tools/compat1_spec.sh <tag>` (stage + main + widened, JDRUBY_RE_CACHE=0, -j8,
120 s per file; `SRC_BIN=<binary>` puts a frozen binary into the stage). Per-file diffs:
`tools/compat1_cmp.py OLD.json NEW.json`; top missing files: `tools/compat1_missing.py`.

Main set: **c1a 17716 / 18374 (96.4%)** -> **c1z 17724 (96.5%)**. c1a was already below s10f
(17753) by two regressions from others' changes, both still open and reported:
language/magic_comment_spec 54 -> 0 (crash: driver.rs:1680 `std::env::args()` panics on a
non-UTF-8 argv element; cg24, tests/gems/repro/compat1_nonutf8_argv.sh) and
core/hash/element_set 13 -> 12 (runtime hash.rs:525 keeps a String key with a singleton
class uncopied; obj1/obj2, tests/gems/repro/compat1_hash_key_singleton.rb). With those two
the main set is 17779 (96.8%). Target 99% NOT reached: the remaining 595 missing examples are
spread over ~330 files (largest: module/autoload 17 = runtime const lookup + autoload threads;
language/predefined 9 and kernel/chomp+chop 13 = driver -n/-p/-l/-a (cg24, asked);
kernel/sleep 9 = Fiber scheduler; kernel/eval 9 = front end).

| directory | files | c1a | c1z | ref | % c1z |
|---|---:|---:|---:|---:|---:|
| core/regexp | 24 | 240 | 241 | 258 | 93.4 |
| core/string | 151 | 3865 | 3868 | 3963 | 97.6 |
| core/struct | 30 | 159 | 162 | 170 | 95.3 |
| language | 80 | 2798 | 2799 | 2948 | 94.9 |
| (all other main dirs) | 956 | 10654 | 10654 | 11035 | 96.5 |
| **TOTAL** | **1241** | **17716** | **17724** | **18374** | **96.5** |

Widened set: **c1a 10885 / 14250 (76.4%)** -> **c1z 11053 (77.6%)** (biggest gains: fiber/raise
+49, rational/exponent +19, marshal +28, core/time +32, io-wait +11, thread/* +17 from
Thread#raise cause rules and other workers' changes). Target 90% NOT reached. Regressions
vs s10fw still open in c1z (all present in c1a too, not from compat1 changes): env
delete_if/keep_if/reject/select 9 examples (ENV sync, misc.rs), conditionvariable/wait 2,
fiber/inspect 1. 39 files time out in c1z (44 in c1a),
all timeouts in thread/queue/io/process/socket/net-ftp; 14 of the thread ones are one bug
(`Thread#status` is "sleep" for a runnable thread that only called Thread.pass, so the
fixtures' `Thread.pass until t.status == "run"` spins: runtime sched.rs:97, obj2,
tests/lang/05_exceptions/compat1_kill_passing_thread.rb).

Fixed this round (core, each with a test == CRuby 4.0.9 in tiers 0/1/2):

| cause | spec effect | where | test |
|---|---|---|---|
| Fiber#raise missing | fiber/raise 4 F 53 E -> 3 F 5 E | conc.rs `f_raise`, `f_yield`, `raise_args_exc` | tests/lang/05_exceptions/compat1_fiber_raise.rb |
| Rational#** (coerce, 0 ** negative, integral Rational and bignum exponents, Complex for negative bases) | rational/exponent 17 F 2 E -> 0 | numeric.rs (rational.c nurat_expt) | tests/lang/01_numbers/compat1_rational_pow.rb |
| Marshal: compare_by_identity (C:Hash), old float dumps (load_mantissa), EOFError + binmode on streams, Hash/Struct/Regexp ivars, _dump String ivars, Regexp encodings, non-ASCII class names, anonymous module message; streams read only the bytes needed | marshal dump 176 -> 194, load 229 -> 239 | marshal.rs | tests/stdlib/compat1_marshal_cmp_id_float.rb |
| Regexp#options lacked FIXEDENCODING; == by fixed-ness | regexp +1, language/regexp +1 | regexp.rs `re_fixed` | tests/lang/14_regexp/compat1_regexp_options_fixed.rb |
| Time.new coercion (month #to_str, sec/offset #to_int/#to_str, nil year, year-only String) | core/time 517 -> 549 | time.rs | tests/lang/17_ruby4/compat1_time_new_coerce.rb |
| Struct#inspect in anonymous namespaces, Struct#hash per class, String#sum(bits), each_byte size | +6 | struct_.rs, string.rs, enumerator.rs | tests/lang/13_struct_comparable/compat1_struct_sum_bytes.rb |
| zlib streaming Deflate/Inflate, block form 16 KB chunks | zlib/deflate 7 -> 12 | zlib.rs, lib/zlib.rb | tests/stdlib/compat1_gzip_flush_sync.rb |
| IO#wait(events, timeout) + IO::READABLE/WRITABLE/PRIORITY; File#chown; read closed by another thread -> IOError | file/chown +1 | io.rs | tests/stdlib/compat1_io_wait_events.rb, tests/stdlib/compat1_close_while_reading.rb |
| big writes to a blocking FIFO block every green thread | (rack multipart) | sys.rs `write_all_fd` | tests/stdlib/compat1_pipe_big_write_thread.rb |

## Results, main set (round 8 = latest full run, jd8.json, `--baseline jd7.json`)

| directory | files | jdruby passed | ref examples | % | ok | fail | load-error | aborted | crash/timeout |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| language | 80 | 2621 | 2948 | 88.9 | 30 | 49 | 0 | 1 | 0 |
| core/array | 132 | 2727 | 2910 | 93.7 | 76 | 56 | 0 | 0 | 0 |
| core/basicobject | 14 | 152 | 172 | 88.4 | 8 | 6 | 0 | 0 | 0 |
| core/class | 8 | 45 | 54 | 83.3 | 5 | 3 | 0 | 0 | 0 |
| core/comparable | 7 | 52 | 54 | 96.3 | 6 | 1 | 0 | 0 | 0 |
| core/enumerable | 61 | 472 | 536 | 88.1 | 36 | 25 | 0 | 0 | 0 |
| core/enumerator | 73 | 344 | 432 | 79.6 | 30 | 43 | 0 | 0 | 0 |
| core/exception | 39 | 163 | 250 | 65.2 | 20 | 18 | 0 | 0 | 1 |
| core/false | 9 | 11 | 13 | 84.6 | 7 | 2 | 0 | 0 | 0 |
| core/float | 50 | 230 | 260 | 88.5 | 40 | 10 | 0 | 0 | 0 |
| core/hash | 69 | 465 | 562 | 82.7 | 38 | 31 | 0 | 0 | 0 |
| core/integer | 70 | 516 | 598 | 86.3 | 47 | 23 | 0 | 0 | 0 |
| core/kernel | 118 | 1871 | 2245 | 83.3 | 57 | 60 | 0 | 0 | 1 |
| core/matchdata | 30 | 156 | 185 | 84.3 | 20 | 10 | 0 | 0 | 0 |
| core/method | 27 | 177 | 199 | 88.9 | 15 | 12 | 0 | 0 | 0 |
| core/module | 86 | 760 | 1076 | 70.6 | 37 | 48 | 0 | 1 | 0 |
| core/nil | 18 | 21 | 27 | 77.8 | 14 | 4 | 0 | 0 | 0 |
| core/numeric | 46 | 233 | 326 | 71.5 | 31 | 15 | 0 | 0 | 0 |
| core/proc | 26 | 187 | 247 | 75.7 | 12 | 14 | 0 | 0 | 0 |
| core/range | 35 | 496 | 606 | 81.8 | 14 | 21 | 0 | 0 | 0 |
| core/regexp | 24 | 158 | 258 | 61.2 | 5 | 19 | 0 | 0 | 0 |
| core/string | 151 | 3455 | 3963 | 87.2 | 59 | 92 | 0 | 0 | 0 |
| core/struct | 30 | 135 | 170 | 79.4 | 17 | 13 | 0 | 0 | 0 |
| core/symbol | 29 | 241 | 270 | 89.3 | 19 | 10 | 0 | 0 | 0 |
| core/true | 9 | 12 | 13 | 92.3 | 8 | 1 | 0 | 0 | 0 |
| **TOTAL** | **1241** | **15700** | **18374** | **85.4** | 651 | 586 | 0 | 2 | 2 |

History (same subsets, same reference): round 2 (first valid run) 12747 / 18374
(69.4%), round 3 14045 (76.4%), round 4 14544 (79.2%), round 5 14674 (79.9%),
round 6 14918 (81.2%), round 7 15516 (84.4%), round 8 15700 (85.4%).
Regressions flagged by `--baseline`: round 6 lazy/collect_concat (fixed: real alias),
round 7 local_variables/warn/defined? 1 each (local_variables fixed), round 8
language/constants_spec 53 -> 51 (two "searches the superclass chain" examples now
see a broken cref after earlier examples; same with --interp and --jit=eager; open).

## Round 16 (spec10: stages s10a..s10f, spec-runs/s10?.json)

Baselines: main **s10a 17669 / 18374 (96.2%)** (`--baseline s9f.json`, no regression), widened
**s10aw 10582 / 14250 (74.3%)** (`--baseline s9fw.json`, no regression), stress 0 crashes.
Main: s10a 17669 -> s10b 17718 (2 regressions: Lazy#collect/#filter no longer aliases; fixed)
-> s10c 17752 -> **s10f 17753 / 18374 (96.6%)** (`--baseline s10a.json`: no regression).
Target 98% (18007) NOT reached. Widened **s10fw 10808 / 14250 (75.8%)** (`--baseline
s10aw.json`: no regression). Stress (5%, seed 9151, tiers 0,1,2): 0 crashes. Final tree:
conform 184/184 in tiers 0/1/2, stdlib 33/33, Rails smokes rails.rb 25 ok + rails_ar.rb 15 ok
(fails: 0), cargo test (lower/syntax/core) ok. Tier rounds s10t-t{0,1,2,j,b}
(`tools/spec9_tiers.sh`, b = JDRUBY_BASELINE_CALLS=1 JDRUBY_BASELINE_LOOPS=1).

Fixed: Regexp#to_s absorbs a whole-source (?flags:...) group, LoadError#path for load,
Rational#<=> via coerce, Enumerator#next runs in a real Fiber, String#initialize returns
self, Complex() nil/encoding/TypeError cases, recursive Array#hash, #hash via to_int,
Enumerator::Chain#rewind, Lazy block checks / take size / to_enum size, Proc#source_location
of a Method proc, Module#deprecate_constant (warnings), Struct.new String name checks /
non-UTF-8 members, String#split captures + limit + $; warning, `it` hidden from binding,
Kernel#warn category to_sym, String#to_sym / Symbol encodings, Symbol#=== / #intern aliases,
Enumerable#compact, #zip conversions, repeated_combination size, String#<< arity, curry
arity, def on frozen objects, singleton_method_added undefined, Class#dup of BasicObject,
Product#initialize_copy, Object.const_get(""), non-ASCII constant names.

Open (routed): eval lineno <= 0 + 'Invalid yield' in eval + -n/-W0 (cg16), Thread#[] fiber-local
(rt13), autoload thread visibility, Proc#== env-less, finalizers/_id2ref, IBM437/mac
transcoders, String#crypt (no crate chosen), top_level_spec timeout, BasicObject lexical
constant lookup, Regexp.union with ASCII-incompatible pieces.

## Round 15 (spec9: stages s9a..s9e, spec-runs/s9?.json)

Baselines on spec9's build (shared tree incl. spec8's unbuilt last edits): main **s9a 17566 /
18374 (95.6%)**, `--baseline s8f.json`: no regression (spec8's last edits verified);
widened **s9aw 10536 / 14250 (73.9%)**, `--baseline s8aw.json`: 1 regression
(core/marshal/load_spec 216 -> 214: `Marshal.load(freeze: true)` froze an object before
`#extend`; fixed in marshal.rs 'e' record).

Main set: s9a 17566 -> s9b 17630 -> s9c 17665 -> s9e 17669 -> **s9f 17669 / 18374 (96.2%)**
(final tree, `--baseline s9a.json`: no regression). Target 97% (17823) NOT reached.
Widened: s9aw 10536 -> s9ew 10575 (2 regressions: library/coverage/result lines 12 -> 7,
branches 8 -> 6, caused by my `load(f, true)` going through eval, which Coverage does not
see, and by an extra Inst::Line per call; both fixed/reverted) -> **s9fw 10582 / 14250 (74.3%)** (final tree, `--baseline s9aw.json`: no regression;
39 crash/timeout files, 0 crashes, all timeouts in io/file/process/socket/net-ftp/thread/
queue groups, routed). Stress (`--stress 5 --seed 9151 --tiers 0,1,2`, 62 files): 0 crashes
on s9e and on s9f. Final tree also: conform 182/182 in tiers 0/1/2, stdlib 30/30, Rails
smokes 24 + 15 ok (fails: 0), `cargo test -p jdruby-lower -p jdruby-syntax -p jdruby-core` ok.

Ranked (s9f, top missing): module/autoload 17, language/predefined 9, kernel/sleep 9
(Fiber.set_scheduler), kernel/eval 9, kernel/chomp 8 + chop 5 (-W0/-n CLI), language/method 7
(Ripper), language/constants 6, string/encode 6 (IBM437 / mac transcoders), string/crypt 6,
string/chilled_string 6, module/deprecate_constant 5, kernel/system 5,
exception/top_level 5 (timeout, rt13), basicobject/instance_eval 5, then 4 each:
language/variables, singleton_class, regexp/encoding, predefined/toplevel_binding,
it_parameter, defined, struct/new, string/to_sym, split, initialize, chomp, regexp/union,
proc/source_location, module/prepend, kernel/warn, require, Complex, lazy/to_enum,
lazy/select, chain/rewind, array/hash. Helpers: `tools/spec9_tiers.sh <stage>` (tier consistency, 4 modes),
`tools/spec9_final.sh <stage> <main-base> <wide-base>` (main + widened + stress, sequential).

Fixed in round 15 (core): Hash#count/#entries/#map through an overridden `#each`
(hash.rs `each_overridden`); Regexp from a single-byte ASCII-compatible source
(Windows-125x, ISO-8859-*, IBM*): bytes kept, compiled/matched with Onigmo ISO-8859-1
tables (regexp.rs kind 5; prawn); Proc#==/#eql? (same body/env/self/lambda), Proc subclass
dup/clone keep the class; IO#putc (#to_int, dynamic #write); ObjectSpace.each_object
(class/module filter, enumerator, count) and count_objects (TOTAL/FREE/T_*), on rt11's
`heap_objects` (core/objectspace 54 -> 78 / 107, each_object_spec 0 -> 24); Numeric#remainder
(coerce, dynamic < / > / ==); Range.allocate + private Range#initialize (FrozenError,
subclasses via #initialize); Range#each stops without #succ on the end; Range#reverse_each
(bignum/beginless, Enumerable fallback) and its enumerator size (3.4 rules); Range#min(n)/
max(n) of endless/beginless Integer ranges, exclusive non-numeric #max iterates;
Enumerable#cycle (lazy first pass, n <= 0, arity, size nil/0), Array#cycle(-n) looped
forever; Enumerable#all?/any?/none?/one?/find_index yield the values #each yields (arity
check); Enumerable#minmax with a block iterates once; Array#[] with ArithmeticSequence
(rb_arithmetic_sequence_beg_len_step + subseq_step incl. RangeError); Array#* tries #to_str;
String#concat(self, self) uses the initial value, US-ASCII << 128..255 -> BINARY; Kernel#raise
cause: TypeError for non-exceptions, nil/self cause keeps the existing one, circular causes;
Kernel#load(file, wrap) (anonymous/given module as cref, self = extended clone of main) and
$LOAD_PATH entries with only #to_path; Kernel#String via rb_check_funcall rules
(respond_to?/method_missing); Method#inspect: alias `name(original)`, receiver singleton
class `#<Class:String>(Module)`; instance_eval(arg) { } ArgumentError; Module#prepend with
no argument; Binding locals exclude `_1`.._9 (NameError "numbered parameter").
Front end: a call whose receiver spans lines takes the line of the method name
(lower.rs call(); activesupport backtrace_cleaner "-> do ... end.call", `.map` chains).

Tier consistency (first run, `tools/spec9_tiers.sh s9t`): language + core/array, string,
hash, kernel, integer, float (670 files) in JDRUBY_TIER=0, 1, 2 and JDRUBY_JIT_CALLS=2
JDRUBY_JIT_LOOPS=2: 13053 / 13486 in all four modes and **no file differs** between modes.

Routed: Time#succ exists (not in CRuby 4.0) -> std11 (range/Time TypeError specs, 4 ex);
widened per-file lists io/file/dir/process/socket/time/marshal/stringio/net-ftp -> std11
(2351 missing in 289 files), fiber/thread/queue/mutex -> rt13 (483 in 66 files,
Fiber.set_scheduler missing also costs kernel/sleep + system). Open (main): autoload thread
visibility, eval negative lineno / caller-local access in instance_eval string, Symbol
encodings (to_sym, inspect), Regexp.union encodings, String#crypt (needs libcrypt: a new
link dependency, not added), singleton-class constant namespaces per object
(language/constants), private top-level defs under load(wrap), Proc#== for env-less procs
from separate calls, finalizers (define_finalizer: GC owner).

## Round 14 (spec8: stages s8a..s8h, spec-runs/s8?.json, each `--baseline` the previous)

Baselines on spec8's own build: main **s8a 17226 / 18374 (93.8%)**, widened **s8aw 10509 /
14250 (73.7%)**. Ranking: `python3 ~/jdruby/spec-runs/rubyspec8.py --report s8a.json --ref
ref.json --rank 100` (new `--rank N` option: files by missing examples + their top cause).

Main set: s8a 17226 -> s8b 17347 -> s8c 17387 -> s8d 17451 -> s8e 17487 -> **s8f 17540 /
18374 (95.5%)** (each `--baseline` the previous: the only regression seen, s8b
module/prepend_features 2 -> 0 = stack overflow from the new prepend_features dispatch, was
fixed in s8c; 1 timeout: core/exception/top_level_spec, cause sent to rt11). The box became
unreachable during s8g: the last edits (Lazy#with_index offset, Integer#[] bignum index,
Integer#coerce(String), String#tr range/broken errors, String#scrub US-ASCII + replacement
check) are NOT built or measured, and no final widened / stress round was run (round
unfinished; 96% not reached).

Fixed in round 14 (main set, by file group): Float#round (CRuby round_half_up/down/even,
float_round_overflow/underflow, rational path for ndigits > 14, half: validation),
Integer#round/floor/ceil arg checks, Integer#pow (Rational exponents, negative base ->
Complex, 3-arg TypeError), Integer#fdiv/Rational#to_f exact (numeric.rs big_ratio_to_f64),
Integer#div coercion, Integer#upto/downto generic path, Float#<=> (coerce, infinite?),
Float#divmod/numerator/denominator, Float::MAX_EXP & co; String#<=> (#to_str / inverse
<=>), String#lines/each_line ($/ default, paragraph mode per rb_str_enumerate_lines,
chomp \r\n, dummy UTF-16/UTF-7), grapheme_clusters (block form, invalid bytes, UTF-16/32),
String#match/match? (get_pat without escaping, dispatched Regexp#match, char positions,
negative positions, broken-string ArgumentError), String#-@ dedup + `"lit".freeze` lowered
to -@ (lower.rs), String#hex, #codepoints/#each_codepoint, start_with? ($~, char boundary);
Regexp encodings (explicit encoding XENC in regexp.rs: Regexp.new of non-UTF-8 sources,
FIXEDENCODING, \u escapes, source encoding, union of UTF-16 pieces, rb_reg_prepare_enc
CompatibilityError rules); MatchData#match/#match_length/#deconstruct_keys;
Array#join (#to_str elements, empty array), Array#fill (range end not clamped),
pack M (qpencode), H/h, U (6-byte forms), u (line length), US-ASCII result encoding;
Array#sample RangeError, permutation size; Hash.[] / #compact / #default_proc= /
#transform_keys!; Enumerator#feed, #each(*args), Product (each_entry, nil with block,
unknown keywords, size), produce(size:), Enumerator kw flag kept for blockless calls
(util.rs enum_for); Module#undefined_instance_methods, #remove_class_variable,
#prepend_features (dispatched), public/private/protected/module_function private,
alias_method keeps initialize & co. private, undef_method frozen/name, Class#initialize,
extend_object dispatched from Kernel#extend; class variables: toplevel access and
"overtaken" RuntimeError (class.rs cvar_lookup_checked); NoMethodError #args and receiver
text (exc.rs recv_desc_dyn); "previous definition of X was here"; Kernel#Float identity,
#String conversions, #respond_to? without respond_to_missing?, #public_send protected,
#singleton_method through singleton modules, #trace_var/#untrace_var (vm.rs hook),
defined?(self.private_method) nil, singleton class frozen state, Struct#to_h pair checks,
SyntaxError#path.

Front-end checks (tests/lang/18_syntax/spec8_frontend.rb, CRuby-identical in tiers 0/1/2):
masgn evaluation order, NoMatchingPatternKeyError key/matchee/message, deconstruct
caching and TypeErrors, flip-flop state in blocks, define_method block return, BEGIN
hoisting, END once, __ENCODING__, eval-created locals across evals, defined?(puts) /
defined?(self.puts) for private methods (the only difference found, fixed in entry.rs).
spec8_frontend2.rb (it/_1 and binding, bare super with repeated _, anonymous forwarding,
nested masgn, safe-nav op-assign, find pattern/pin/alternatives, endless def, heredocs,
__method__ in define_method) was written but NOT yet compared on the box.

Routed: CLI -W0/-n (cg13), exit-time thread kill / top_level_spec hang (rt11), widened
per-file lists (std9, rt11), IO#putc #to_int + dynamic write (std9, io.rs), box.sh upload
breaking on site/node_modules (main).

Ranked at s8a (missing examples; main set): module/autoload 17, language/predefined 13,
regexp/union 13, language/regexp/encoding 9, kernel/sleep 9 (Fiber.set_scheduler),
kernel/load 9 (wrap:, #to_path), kernel/eval 9, singleton_class 8, module/prepend 8,
kernel/chomp 8 + chop 5 (CLI -n, cg13), pack/m 8, method_spec 7 (Ripper), class_variable 7,
class_spec 7, string/lines + each_line 13, alias_method 7, then ~400 files with 1-6.
Cause buckets at s8a: encodings of regexps/strings (~80: "Expected #<Encoding> ==",
CompatibilityError), missing methods (MatchData#match/match_length, Enumerator#feed,
Module#undefined_instance_methods/remove_class_variable/prepend_features,
Kernel#trace_var, String#crypt), coercion protocol (#to_str/#to_int/#coerce on mocks),
warnings (deprecated category, chilled strings, deprecate_constant), ruby_exe CLI flags
(-W0/-n), thread/fiber-local globals ($!, $?), exit-time thread kill (top_level_spec).
Widened (s8aw): socket/addrinfo 135, io/copy_stream 112 (timeout), process/spawn 93
(timeout), file/open 86 (timeout), time/new 57, fiber/raise 57, marshal load/dump 101,
socket/ancillarydata 63, io/set_encoding 43, io/popen 41, net-ftp ~15 timeouts, ... -
per-file lists posted to std9 / rt11 (chat), 41 crash/timeout files.

## Round 13 (spec7: stages s7a..s7g, spec-runs/s7?.json, each `--baseline` the previous)

Main set: s7a 16841 (baseline of this round, = s6e tree + other workers) -> s7b 17010 ->
s7c 17062 -> s7d 17131 -> s7e 17217 -> s7g 17223 -> **s7h 17226 / 18374 (93.8%)** (final tree,
`--baseline s7a.json`: no file below s7a; 1 timeout: core/exception/top_level_spec).
Rows s7a -> s7g (passed): core/kernel 1966 -> 2086, core/string 3701 -> 3808, core/module
926 -> 988, core/hash 504 -> 527, language 2790 -> 2810, core/array 2789 -> 2807,
core/proc 212 -> 225, core/matchdata 156 -> 166, core/method 177 -> 183, core/symbol
254 -> 256, core/struct 150 -> 151. Widened and stress results: see the end of this section.

Fixed in round 13 (largest first):
- require: per-feature require lock (a thread requiring a feature another thread is
  loading waits: entry.rs `wait_feature_lock`, LOADING records the thread) and
  `Thread#backtrace` of suspended green threads (fiber.rs `coro_saved_frame`, exc.rs
  `backtrace_from`, conc.rs) - core/kernel/require_spec no longer hangs (timeout -> 76/80);
  `$LOADED_FEATURES` matching by feature name (literal entry, `./`/`../` names against the
  cwd, `<$LOAD_PATH dir>/name.rb|.so` so a `$LOAD_PATH` change does not reload;
  `feature_provided_by_name`), CRuby's boot-provided features (enumerator.so, thread.rb,
  fiber.so, rational.so, complex.so, pathname.so, ruby2_keywords.rb, set.rb in misc.rs),
  `~/` expansion, verbose "circular require considered harmful" warning, require_relative
  LoadError path/#path; Kernel#load takes #to_path and adds no extension.
- autoload: Kernel#autoload registers on the caller's cref class; autoload in another
  thread is waited for (class.rs AUTOLOADING records the thread).
- Module#const_source_location (definition sites recorded for `X =`, class/module
  keywords, const_set, autoload: entry.rs `const_site_record`/`const_site`), scoped
  constant lookup continues past Object into modules Object includes (CRuby
  rb_const_search_from), private constants enforced for `A::X`, `::X`, `defined?(A::X)`
  and `class A::X` reopen (`private_const_ref`, class.rs `const_private_owner`),
  `public_constant`, NameError for undefined names in private/public_constant,
  const_get/const_defined? name validation, const_missing message uses #name/#inspect.
- String: `[]=` (target located before #to_str, regexp capture/name forms, range
  RangeError, index == size), `slice!` (frozen check first, capture span, negative
  capture never group 0), `byterindex` with Regexp, `rindex`/`byterindex` $~, `gsub`/
  `sub`/`scan` $~ for String patterns and after the call, `gsub!` enumerator,
  `append_as_bytes`, chilled literals and Symbol#to_s results (FL_CHILLED/FL_CHILLED_SYM,
  deprecation warning on first mutation, `+@` dups, clone keeps), encode: 7-bit strings
  between ASCII-compatible encodings without a converter, ISO-2022-JP via EUC-JP,
  fallback: Hash#[] (default/default_proc), "too big fallback string", undef: :replace
  wins over fallback:, unknown target name -> ConverterNotFoundError.
- pack/unpack `P`/`p` (opaque pointer tokens resolved through the packed string's
  association list), strict base64 `m0` raises "invalid base64".
- Regexp `\b`/`\B` use Unicode word characters (regexp.rs `word_bound_unicode`).
- Proc#>>/<< (callable check, lambda-ness), Proc.new on subclasses (+initialize),
  UnboundMethod#super_method, MatchData#values_at ranges, Kernel#singleton_methods
  (superclass singletons, extended modules), caller/caller_locations ranges (nil length,
  negative errors, nil past the stack), Module#attr(name, true/false), Integer("0d1", 10),
  Hash select/reject/transform_values keep compare_by_identity, select!/reject!/keep_if/
  transform_values! enumerators with size, transform_values! in place.
- `$~ = obj` TypeError, back-references read-only through aliases, `$!` restored when a
  block's return/break leaves a rescue clause (lower.rs `restore_errinfo_for_throw`),
  eval forwarding of anonymous `*`/`**`/`&`/`...` directly in the method body (syntax
  lib.rs scope forwarding flags; lower.rs `hidden` inside eval), rb_check_funcall
  semantics in call.rs `call_opt` (a redefined respond_to? decides, then method_missing).

Not done / open: core/exception/top_level_spec timeout; module/autoload thread-visibility
specs; UTF-16 regexps (regexp/union); Emacs-Mule scrub; IBM437 table; eval forwarding
inside blocks (prism rejects it); Kernel#load wrap:; $LOAD_PATH entries with #to_path;
symlinked $LOAD_PATH canonicalization; chilled warning on ivar set / singleton class.

Widened set: s6ew 10459 -> **s7gw 10505 / 14250 (73.7%)** (`--baseline s6ew.json`);
regressions there are std8's (sent in chat 23773): library/coverage/line_stub 3 -> 1
(Coverage.line_stub dropped from lib/coverage.rb), core/time/new 69 -> 66. Gains:
coverage +13 (std8/cg12 loader hook), env select/keep_if/reject +10 (Hash enumerators),
unboundmethod/super_method +4. 41 crash/timeout files (net-ftp, threads/queues/IO/process
as before; crashes core/io/sysread_spec and library/monitor/synchronize_spec, not
reproduced/reduced this round). **Everything measured: 27728 / 32624 (85.0%).**
Stress (`--stress 5 --seed 7071 --tiers 0,1,2` on s7g): 62 files, 0 crashes. No segfault
seen in any spec7 main round (transform_keys_spec ok in s7a..s7g).

## Round 12 (spec6: stages s6a..s6e, spec-runs/s6?.json, each `--baseline` the previous)

Main set: s5e 16770 -> s6a 16781 -> s6b 16806 -> s6c 16835 -> **s6e 16818 / 18374 (91.5%)**;
s6e lost 21 to one SIGSEGV of core/hash/transform_keys_spec (rc -11, default tier, 0 of 24
reruns and 0 of 3 GC-stress runs reproduce; same file crashed once in s3c; sent to rt10) -
16839 without it. Widened set: s5ew 9899 -> s6aw 10323 -> **s6ew 10459 / 14250 (73.4%)**.
**Everything measured: 27277 / 32624 (83.6%).** Stress (`--stress 5 --tiers 0,1,2`): seed
6061 on s6c 0 crashes of 62 files; seed 6062 on s6e see below.

Rows that changed s5e -> s6e (passed): core/string 3669 -> 3701, core/array 2776 -> 2789,
core/kernel 1959 -> 1966, language 2784 -> 2789, core/regexp 212 -> 213, core/symbol 253 -> 254,
core/hash 494 -> 483 (the crash above; 504 counting transform_keys' 21).
Widened s5ew -> s6ew: core/encoding 399 -> 610 (of 633), core/io 838 -> 1033 (IO::Buffer),
core/gc 8 -> 39 (of 41), core/objectspace 26 -> 54 (of 107), core/time 446 -> 466,
library/stringio 506 -> 519, core/thread 113 -> 174 (not spec6's: other workers' changes),
library/openstruct 29 -> 30.

New in round 12:
- `IO::Buffer` (pure Ruby, `lib/jdruby/io_buffer.rb`, autoloaded by kernel.rs init_location):
  internal/mapped/file-mapped (shared maps use pread/pwrite on a dup'ed fd, so writes are
  visible across processes; private maps copy)/string-backed (`.for` with and without a
  block, `.string`) buffers, slices with CRuby 4.0 validity rules, transfer/free/resize/
  locked, all get/set value types, each/values/each_byte, copy, <=>, hexdump/inspect,
  & | ^ ~ and the in-place forms with mask-overlap checks, read/write/pread/pwrite.
  core/io/buffer: **195 / 198** (left: 2 fork examples - `Process.respond_to?(:fork)` is
  true but fork raises NotImplementedError (std7); String#for locking of the source string
  ("can't modify string; temporarily locked") needs rb_str_locktmp in String).
- `Encoding::Converter` (pure Ruby, `lib/jdruby/encoding_converter.rb`): new with all option
  forms (Hash, Integer flags, replace:, newline/xml decorators), convert, primitive_convert
  (offset/size, partial_input/after_output, all return symbols, destination-full buffering,
  read-again bytes), finish, last_error, primitive_errinfo, putback, insert_output,
  replacement(=), convpath, search_convpath, asciicompat_encoding, ==, inspect;
  decoding per encoding (UTF-8/16/32, EUC-JP, Shift_JIS/Windows-31J, Big5/GBK/EUC-KR
  family, single-byte) gives CRuby's error/read-again split; ISO-2022-JP output via EUC-JP.
  Also InvalidByteSequenceError/UndefinedConversionError accessors (error_bytes,
  readagain_bytes, incomplete_input?, error_char, source/destination_encoding(_name)).
  core/encoding/converter: all files pass except search_convpath "no path" (BINARY ->
  Emacs-Mule) and convert to macCyrillic (no transcoder for the mac encodings).
- core/encoding: dummy encodings are not ascii_compatible?; 26 missing encodings appended
  (Encoding.list 74 -> 100, CRuby 103: CP850/CP852/CP855/CP950 are still aliases of
  IBM850/IBM852/IBM855/Big5 here); Encoding.find("external"/"filesystem"/"locale"/
  "internal") and the non-ASCII-name error; String#encode to/from the BOM'd UTF-16/UTF-32.
- GC surface (misc.rs ObjectSpace/GC section, with std7's ok): GC.count/stat (all keys
  Integer, stat(Symbol)/stat(Hash), errors)/enable/disable/stress(=)/auto_compact(=)/
  measure_total_time(=)/total_time/compact/latest_gc_info/config, GC::Profiler,
  GC#garbage_collect; ObjectSpace::WeakKeyMap. `ObjectSpace.each_object` still raises
  (needs a heap walk from the collector: asked rt10).
- Coverage: implementation `lib/jdruby/coverage.rb` (lines/oneshot_lines on a :line
  TracePoint) + runtime hook `entry.rs script_loaded` / `COVERAGE_ON` +
  `jdruby_lower::executable_lines`; NOT active yet: needs cg10's loader call and std7's
  ok to point lib/coverage.rb at it (library/coverage stays 62 / 186).
- String: Encoding::CompatibilityError from include?/end_with?/count/delete/squeeze/tr/
  tr_s/strip family/center/ljust/rjust/insert/byteindex/byterindex (enc_check);
  casecmp/casecmp? convert with #to_str and return nil for incompatible encodings.
- Regexp: a non-ASCII EUC-JP / Windows-31J source compiles with Onigmo's own encoding
  (Regexp.new and /e /s literals) and refuses other non-ASCII subjects
  ("incompatible encoding regexp match (EUC-JP regexp with UTF-8 string)").
- Bare `super` with repeated `_` parameters passes every value (jdruby-lower
  dup_param_name; the first `_` stays the local); inside a block still the old behaviour.
- rb_inspect: a non-String #inspect result goes through #to_s (call.rs inspect_str);
  Array#fetch_values; Hash#replace copies default/default_proc; Kernel#dup ->
  initialize_dup, #clone -> initialize_clone(orig, freeze:) (Rails: activemodel dup);
  include ordering keeps a module's last position (class.rs mro_module: Rails actionpack
  `include ActionDispatch::Assertions` after Behavior).
- tools/rubyspec.py: each spec file runs in its own session and the whole process group is
  killed on timeout/exit (earlier rounds left orphaned wait_spec processes running for hours).

## Round 11 (spec5: stages s5a..s5e, spec-runs/s5?.json, each `--baseline` the previous)

Main set: s4h 16565 -> s5a 16572 -> s5b 16631 -> s5c 16728 -> s5d 16767 -> **s5e 16770 / 18374 (91.3%)**, 736 ok / 503 fail / 2 timeouts (exception/top_level, kernel/require: std area).
Widened set: s4hw 9692 -> s5cw 9823 (68.9%) -> **s5ew 9899 / 14250 (69.5%)** (core/math 168 -> 239, core/tracepoint 0 -> 75, core/encoding 384 -> 399). **Total 16770 + 9899 = 26669 / 32624 (81.7%)** (round 10: 26257, 80.5%). No open regressions
(s5cw had core/thread/backtrace/location/label_spec 15 -> 14: the new "(eval at F:L)" path
broke Location parsing; fixed in s5d, kernel.rs location_new). core/tracepoint 0 -> 75 / 79.

**TracePoint** (new): runtime hooks at the end of crates/jdruby-runtime/src/entry.rs
("trace hooks": `TRACE_MASK` atomic = union of the enabled TracePoints' events,
`trace_on`, `trace_fire`, `jd_rt_trace`), class in lib/jdruby/tracepoint.rb (autoloaded,
kernel.rs `init_location`; natives `__jd_trace_set/_binding/_proc/_in` in kernel.rs
`init_trace`; `Kernel#set_trace_func` on top). Fire sites: interpreter (crates/jdruby-interp
`exec` :call/:b_call/:class + exits, `Op::Line` :line), call.rs `invoke_builtin_traced`
(:c_call/:c_return), exc.rs `raise_value` (:raise), entry.rs `jd_rt_exc_take` (:rescue),
conc.rs thread body (:thread_begin/:thread_end, std6). While the mask is non-zero:
no promotion, no OSR, the trampoline ignores installed compiled code. Cost when never
enabled: one relaxed load + branch at each `Line` op and each interpreted entry/exit.
Limitations: code already compiled and called directly (method entries pointing at
LLVM code, the AOT-compiled main script of tier 1 when it has loops, all of tier 2)
fires no events; :return/:end line numbers are the last executed line (CRuby: the `end`
line); Integer#+ etc. on the interpreter's fast path fire no :c_call; `TracePoint#binding`
sees only env-captured locals; :script_compiled / `eval_script` / `instruction_sequence`
are not produced. Remaining 4 failures: thread_begin/end inspect (needs the conc.rs hook
in the snapshot), binding locals, eval_script.

Fixed in round 11: Range#overlap?, Range#bsearch (CRuby port: float mapping, generic
Integers, beginless/endless, type check before the enumerator), Integer#<=> (exact
Integer/Float comparison, coerce), Integer#chr (encodings, default_internal, errors),
Kernel#Rational (nurat_convert port, exception:), Kernel#sleep (divmod objects),
Numeric#step (to/by given twice, size of a String step, float step size),
String#unicode_normalize/normalize!/normalized? (stdlib normalize.rb like CRuby,
Encoding::UNICODE_VERSION), Encoding.default_internal/external= recorded (and used by
String#encode with no target), String#split (limit keeps trailing empties, awk mode
without NUL, invalid byte sequence, limit range), #chomp ($/, smart "\n"), #oct
(rb_str_to_inum -8), #rjust/ljust/center arity, #succ! on "", sub/gsub `\+`,
#partition/#rpartition encodings, String#encode xml: check; eval default file
"(eval at FILE:LINE)"; Regexp.linear_time? (lookaround/atomic/possessive are linear in
CRuby 3.3+, "flags ignored" warning); POSIX brackets [[:digit:]] [[:space:]] [[:word:]]
Unicode again (regexp.rs posix_unicode); non-fixed ASCII patterns match BINARY strings
byte-wise (Re::for_enc); pack a/A/Z/b/B/h/H with nil; Module#alias_method frozen check;
raise E, k: v (Hash message); Math.gamma/lgamma/ldexp/frexp/erf/erfc/expm1/log1p
(numeric.rs init_math).

GC stress harness: `rubyspec.py --stress PCT --seed N --tiers 0,1 <subsets>` reruns a
random PCT% of the files under JDRUBY_GC_STRESS=1 JDRUBY_GC_VERIFY=1 per tier and prints
every crash with file, tier and seed (spec-runs/stress1.log, stage s5c, seed 1797321475: 62 of 1241 main-set files x tiers 0,1, 0 crashes).

## Round 10 (spec4: stages s4a..s4h, spec-runs/s4?.json, each `--baseline` the previous)

Main set: s3f 16141 -> s4a 16192 -> s4b 16246 -> s4c 16340 -> s4d 16339 -> s4e 16410 ->
s4f 16461 -> s4g 16557 -> **s4h 16565 / 18374 (90.2%)**, 720 ok / 519 fail / 0 aborted /
2 timeouts. Regressions seen and fixed in the next stage: core/kernel/raise_spec 38 -> 37
(s4a, backtrace_locations with Location arrays), core/kernel/Rational_spec (s4c, ".52".to_r),
core/module/prepend_spec 46 -> 0 (s4d, stack overflow on a cyclic prepend: now ArgumentError
in m_prepend). Flaky: core/hash/transform_values_spec crashed once in s4f under full load
(not reproducible: 200 parallel runs under JDRUBY_GC_VERIFY=1 + 300 plain runs clean; handed
to rt8). Widened set: s3ew 9601 -> s4fw 9691 -> **s4hw 9692 / 14250 (68.0%)**, 1 aborted,
42 timeouts (library/socket/tcpsocket/local_address_spec 16 -> 14 is environmental: the s4f
and s4h binaries both give 14 in isolation). **Honest total: 16565 + 9692 = 26257 / 32624
(80.5%)** (round 9: 25742, 78.9%).

Rows that changed s3f -> s4h (passed / ref): language 2745 -> 2773 (94.1%), core/array
2728 -> 2766, core/kernel 1875 -> 1930, core/module 851 -> 922 (85.7%), core/string 3525 -> 3606,
core/range 497 -> 535, core/regexp 181 -> 204, core/hash 472 -> 494, core/integer 516 -> 529,
core/symbol 241 -> 253, core/proc 201 -> 212, core/numeric 282 -> 293, core/enumerable
478 -> 486, core/exception 219 -> 223, core/struct 147 -> 150, core/nil 21 -> 24,
core/basicobject 153 -> 155, core/enumerator 344 -> 345.

Fixed in round 10: **lexical refinements** (below); Exception#backtrace_locations returns
Thread::Backtrace::Location (cached, consistent with set_backtrace); Kernel#__callee__;
Binding#source_location; Struct.new(nil, ...) and Struct subclasses defining structs;
super() in define_method inside a singleton method (call.rs Bmethod home_me); Module
subclass .new + Module#initialize running the block; Hash#to_proc; String#to_r lenient
prefix; interpolation encoding negotiation + Encoding::CompatibilityError (entry.rs
str_concat_parts -> string.rs interp_concat; lone "#{x}" starts from a source-encoded "",
"\u" forces UTF-8 in binary sources); Array#join / sprintf %s / String#[]= / index / sub /
gsub encoding negotiation; Array |, &, -, union, intersection, difference use eql? without
#hash for small arrays (CRuby SMALL_ARRAY_LEN 16); Integer << / >> with Bignum widths;
"given block not used" / "block supersedes default value argument" warnings; Regexp.union
(CRuby encoding rules, to_regexp, Symbols, /(?!)/), Regexp.new subclasses + ignorecase /
flags warnings, Regexp#initialize; Range#step/% (CRuby 3.4 range_step), Range#include? /
cover? (r_cover_range_p, string and non-linear rules); String#bytesplice (all arities,
checks); String#dump (CRuby escapes); Complex() / String#to_c parser (fractions, polar,
units, `_`), Complex conversions, coerce, eql?, rationalize, rectangular checks, marshal_dump;
Numeric zero?/nonzero?/eql?/coerce/dup/clone/quo; Proc#to_s binary encoding; Module#name and
Symbol#name return the same frozen String; Symbol#casecmp(?); Kernel#protected_methods;
nil.rationalize.

### Lexical refinements (round 10)

`using` gives the calling scope a NEW cref (copy of the current one: class, parent, default
visibility) and records its active refinements in a side table (RCref layout unchanged):
`crates/jdruby-runtime/src/class.rs` `cref_set_refs` / `cref_refs` (cref address -> flat
Array `[target0, refinement0, ...]`; every such cref + Array is also kept in the hidden
`BasicObject.__refcrefs` Array, so the non-moving collector never frees them and addresses
are never reused; `cref_refs` walks the parent chain, so nested class bodies and
Module.new/class_eval/instance_exec blocks see the enclosing refinements). The new cref
replaces `frame.data` (top level, eval, class body) or the block proc's cref
(`crates/jdruby-core/src/module.rs` `using_in`); methods defined before `using` keep the old
cref. A refine block's scope holds the live entry `(true, module)` = all refinements of the
enclosing module at lookup time (class.rs `expand_refs`). Dispatch
(`crates/jdruby-runtime/src/call.rs` `dispatch`): only after the first refine/using
(`refinements_on()`) it reads `site_refs(th)` = refinements of the innermost Ruby frame's
cref (builtin frames hide them unless flagged `FRAME_REFINE_CALLER`: send/__send__/
public_send); refined sites use `find_method_refined` (class.rs: per ancestor, its active
refinements latest first, each with its included modules, before the ancestor's own table)
and never fill the CallCache, so compiled direct calls and cached lookups only see
unrefined results; `using` bumps method_serial; a method added to a Refinement sets the
refined class's operator redef bits. `super` in a refined method: refinement's included
modules, then the refined class's own method, then its ancestors (call.rs `refined_super`).
`&:sym` at a refined site builds a refinement-aware proc (`sym_proc_call_refined`), `&obj`
honours a refined `to_proc`; Kernel#method/public_method/respond_to? and
Module#instance_method honour the caller's refinements (proc_.rs `find_method_at_caller`).
Module#refine returns the Refinement; Refinement#target/import_methods (copies owned by the
refinement, ArgumentError for C methods, ancestors warning), Refinement#include/prepend
raise, append_features/prepend_features/extend_object undefined, including/prepending/
extending a refinement raises; Module#refinements, Module.used_modules/used_refinements;
main.using only at top level, Module#using not in methods. Global prepend removed.
Specs: core/module/refine_spec 0 (aborted) -> 38/38, core/module/using_spec 20/20,
core/main/using_spec 10/10, core/refinement/* 25/25, core/module/refinements_spec and
used_refinements_spec pass. net-imap and the Rails path load with it.

Crash/timeout list (main set): timeouts core/exception/top_level_spec (sleep inside a Fiber
inside a Thread) and core/kernel/require_spec (concurrent require) - conc/require, std5/std6.
Widened crashes: core/env/element_set_spec (setenv panic on "foo="), core/io/sysread_spec,
library/monitor/synchronize_spec; core/thread/raise_spec dies in mspec (exception backtrace
is a Hash: Thread#raise passes its kwargs as backtrace).

Top remaining main-set causes (s4h): 40 "Expected false == true", 39 Encoding results
(regexp/string literal encodings, US-ASCII results), 23 Encoding::CompatibilityError not
raised (regexp encodings, Complex of UTF-16 strings, element_set, modulo), ~60 argument
validation (ArgumentError/TypeError not raised), 13 "no implicit conversion of nil into
String", 12 NameError not raised (constants: language/constants_spec, const_source_location
37), 9 String#unicode_normalized? missing (+14 unicode_normalize), core/kernel/require_spec
80 (timeout), core/string/encode_spec 41, core/numeric/step_spec 22, core/kernel/Rational_spec.

## Round 9 (spec3: stages s3a..s3f, spec-runs/s3?.json, each `--baseline` the previous)

Main set: s3a 15700 (= r8) -> s3b 15848 -> s3c 15925 -> s3d 15984 -> s3e 16126 ->
**s3f 16141 / 18374 (87.8%)**, 674 ok / 564 fail / 1 aborted / 2 timeouts. No regressions
except one flaky core/hash/transform_keys crash in s3c (not reproducible in 12 serial runs)
and core/kernel/gets_spec 2 -> 1 in s3e (stdin-dependent ARGF example).
Widened set: s3dw 9446 (66.3%) -> **s3ew 9601 / 14250 (67.4%)**, 3 crashes, 39 timeouts.
**Honest total: 25742 / 32624 (78.9%).**

Rows that changed r8 -> s3f (passed / ref, %): language 2621 -> 2745 (93.1),
core/exception 163 -> 219 (87.6), core/module 760 -> 851 (79.1), core/regexp 158 -> 181 (70.2),
core/numeric 233 -> 282 (86.5), core/proc 187 -> 201 (81.4), core/struct 135 -> 147 (86.5),
core/hash 465 -> 472 (84.0), core/comparable 52 -> 54 (100), core/string 3455 -> 3505 (88.4),
core/enumerable 472 -> 478, core/kernel 1871 -> 1875, core/basicobject 152 -> 153, core/range 496 -> 497.
Widened s3dw -> s3ew: library/coverage +62, library/csv +33, core/argf +20 (ARGF landed),
library/stringio +12, core/data +9, core/thread +8, library/stringscanner +7.

Fixed in round 9: break from a proc whose receiving call returned -> LocalJumpError
(exc.rs do_throw/fix_dead_break; break_spec no longer aborts; conform nonlocal.rb passes);
Enumerable#find not-found detection; Regexp `\u{...}`/`\uHHHH` escapes (+ Unicode escape
errors), #named_captures, #~, .try_convert, .timeout(=), quote(Symbol); Numeric#step and
ArithmeticSequence#each float stepping (CRuby ruby_float_step) and generic numerics;
Module#set_temporary_name + permanent/temporary module naming (class.rs const_set naming);
recursion guards for Hash#==/eql?/hash, Array#<=>, Comparable#==; `private :m` with a
prepended module (set_visibility); defined? for all op-assign forms and array literals;
`a[*x] = v` value; SignalException/Interrupt (signo/signm), SystemCallError.new (Errno
class selection, location, conversions); Exception#full_message(highlight:, order:) and
#detailed_message(highlight:); Struct/Data#deconstruct_keys; String case-mapping options
(:ascii/:turkic/:lithuanian/:fold validation); Module#define_method validation, private
initialize, arity check of define_method bodies; Proc#arity (CRuby min/max rule); Errno::ENOTSUP.

Open crashes/timeouts after round 9: main: core/module/refine_spec aborts (refinements are
global: `using` prepends; lexical refinements need dispatch support - main 23132);
core/exception/top_level_spec hangs (sleep in a Fiber inside a Thread never reports stop?;
std4); core/kernel/require_spec hangs in "require (concurrently)" (std4/cg7).
Widened: core/env/element_set (setenv panic), core/io/sysread, library/monitor/synchronize
(std4); TracePoint missing (core/tracepoint 0/79); library/syslog needs the ext.

## Results, widened set (all other core/ dirs + library/, round 8: refw.json / jdw8.json)

Reference passing examples of the same files are the 100% line (the reference has no
openssl/readline/yaml extensions, so those count 0 examples).

| directory | files | jdruby passed | ref examples | % | ok | fail | load-error | aborted | crash/timeout |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| core/argf | 35 | 0 | 166 | 0.0 | 0 | 35 | 0 | 0 | 0 |
| core/binding | 12 | 52 | 100 | 52.0 | 2 | 10 | 0 | 0 | 0 |
| core/builtin_constants | 1 | 15 | 27 | 55.6 | 0 | 1 | 0 | 0 | 0 |
| core/complex | 43 | 121 | 169 | 71.6 | 25 | 18 | 0 | 0 | 0 |
| core/conditionvariable | 4 | 4 | 11 | 36.4 | 2 | 2 | 0 | 0 | 0 |
| core/data | 13 | 62 | 90 | 68.9 | 6 | 7 | 0 | 0 | 0 |
| core/dir | 34 | 266 | 333 | 79.9 | 16 | 18 | 0 | 0 | 0 |
| core/encoding | 45 | 379 | 633 | 59.9 | 10 | 35 | 0 | 0 | 0 |
| core/env | 45 | 116 | 202 | 57.4 | 16 | 28 | 0 | 0 | 1 |
| core/fiber | 15 | 48 | 206 | 23.3 | 4 | 11 | 0 | 0 | 0 |
| core/file | 111 | 755 | 915 | 82.5 | 80 | 29 | 0 | 0 | 2 |
| core/filetest | 25 | 86 | 89 | 96.6 | 23 | 2 | 0 | 0 | 0 |
| core/gc | 18 | 8 | 41 | 19.5 | 3 | 15 | 0 | 0 | 0 |
| core/io | 109 | 838 | 1667 | 50.3 | 33 | 71 | 0 | 0 | 5 |
| core/main | 7 | 20 | 27 | 74.1 | 4 | 3 | 0 | 0 | 0 |
| core/marshal | 6 | 395 | 504 | 78.4 | 4 | 2 | 0 | 0 | 0 |
| core/math | 29 | 168 | 243 | 69.1 | 18 | 11 | 0 | 0 | 0 |
| core/mutex | 7 | 20 | 39 | 51.3 | 2 | 4 | 0 | 0 | 1 |
| core/objectspace | 29 | 26 | 107 | 24.3 | 13 | 16 | 0 | 0 | 0 |
| core/process | 92 | 173 | 401 | 43.1 | 62 | 28 | 0 | 0 | 2 |
| core/queue | 15 | 17 | 48 | 35.4 | 12 | 1 | 0 | 0 | 2 |
| core/random | 10 | 84 | 87 | 96.6 | 8 | 2 | 0 | 0 | 0 |
| core/rational | 32 | 123 | 158 | 77.8 | 23 | 9 | 0 | 0 | 0 |
| core/refinement | 8 | 8 | 25 | 32.0 | 2 | 6 | 0 | 0 | 0 |
| core/set | 57 | 119 | 176 | 67.6 | 25 | 31 | 0 | 0 | 1 |
| core/signal | 3 | 22 | 53 | 41.5 | 1 | 2 | 0 | 0 | 0 |
| core/sizedqueue | 16 | 20 | 64 | 31.2 | 11 | 3 | 0 | 0 | 2 |
| core/systemexit | 2 | 5 | 6 | 83.3 | 1 | 1 | 0 | 0 | 0 |
| core/thread | 55 | 100 | 398 | 25.1 | 15 | 31 | 0 | 1 | 8 |
| core/threadgroup | 5 | 4 | 8 | 50.0 | 2 | 3 | 0 | 0 | 0 |
| core/time | 66 | 421 | 654 | 64.4 | 40 | 26 | 0 | 0 | 0 |
| core/tracepoint | 20 | 0 | 79 | 0.0 | 0 | 20 | 0 | 0 | 0 |
| core/unboundmethod | 21 | 84 | 106 | 79.2 | 12 | 9 | 0 | 0 | 0 |
| core/warning | 5 | 21 | 31 | 67.7 | 1 | 4 | 0 | 0 | 0 |
| library/English | 2 | 26 | 26 | 100.0 | 2 | 0 | 0 | 0 | 0 |
| library/abbrev | 1 | 4 | 4 | 100.0 | 1 | 0 | 0 | 0 | 0 |
| library/base64 | 6 | 20 | 26 | 76.9 | 3 | 3 | 0 | 0 | 0 |
| library/bigdecimal | 59 | 352 | 370 | 95.1 | 51 | 8 | 0 | 0 | 0 |
| library/cgi | 88 | 38 | 43 | 88.4 | 86 | 2 | 0 | 0 | 0 |
| library/coverage | 13 | 0 | 186 | 0.0 | 0 | 13 | 0 | 0 | 0 |
| library/csv | 42 | 0 | 33 | 0.0 | 0 | 42 | 0 | 0 | 0 |
| library/date | 111 | 296 | 298 | 99.3 | 110 | 1 | 0 | 0 | 0 |
| library/datetime | 36 | 180 | 180 | 100.0 | 36 | 0 | 0 | 0 | 0 |
| library/delegate | 24 | 54 | 74 | 73.0 | 19 | 5 | 0 | 0 | 0 |
| library/digest | 68 | 124 | 129 | 96.1 | 65 | 3 | 0 | 0 | 0 |
| library/drb | 1 | 0 | 2 | 0.0 | 0 | 1 | 0 | 0 | 0 |
| library/erb | 13 | 46 | 53 | 86.8 | 8 | 5 | 0 | 0 | 0 |
| library/etc | 19 | 35 | 50 | 70.0 | 13 | 6 | 0 | 0 | 0 |
| library/expect | 1 | 6 | 6 | 100.0 | 1 | 0 | 0 | 0 | 0 |
| library/fiddle | 1 | 1 | 1 | 100.0 | 1 | 0 | 0 | 0 | 0 |
| library/find | 2 | 3 | 3 | 100.0 | 2 | 0 | 0 | 0 | 0 |
| library/getoptlong | 10 | 27 | 27 | 100.0 | 10 | 0 | 0 | 0 | 0 |
| library/io-wait | 3 | 0 | 39 | 0.0 | 0 | 2 | 0 | 0 | 1 |
| library/ipaddr | 6 | 29 | 29 | 100.0 | 6 | 0 | 0 | 0 | 0 |
| library/irb | 1 | 0 | 1 | 0.0 | 0 | 1 | 0 | 0 | 0 |
| library/logger | 14 | 55 | 55 | 100.0 | 14 | 0 | 0 | 0 | 0 |
| library/matrix | 97 | 349 | 349 | 100.0 | 97 | 0 | 0 | 0 | 0 |
| library/mkmf | 1 | 0 | 1 | 0.0 | 0 | 1 | 0 | 0 | 0 |
| library/monitor | 6 | 9 | 12 | 75.0 | 5 | 0 | 0 | 0 | 1 |
| library/net-ftp | 56 | 251 | 455 | 55.2 | 42 | 0 | 0 | 0 | 14 |
| library/net-http | 131 | 375 | 378 | 99.2 | 129 | 2 | 0 | 0 | 0 |
| library/objectspace | 7 | 0 | 46 | 0.0 | 0 | 7 | 0 | 0 | 0 |
| library/observer | 5 | 8 | 8 | 100.0 | 5 | 0 | 0 | 0 | 0 |
| library/open3 | 11 | 3 | 4 | 75.0 | 10 | 1 | 0 | 0 | 0 |
| library/openssl | 19 | 0 | 0 | 0.0 | 10 | 9 | 0 | 0 | 0 |
| library/openstruct | 13 | 28 | 32 | 87.5 | 10 | 3 | 0 | 0 | 0 |
| library/optionparser | 2 | 4 | 4 | 100.0 | 2 | 0 | 0 | 0 | 0 |
| library/pathname | 21 | 75 | 77 | 97.4 | 19 | 2 | 0 | 0 | 0 |
| library/pp | 1 | 3 | 3 | 100.0 | 1 | 0 | 0 | 0 | 0 |
| library/prime | 11 | 68 | 68 | 100.0 | 11 | 0 | 0 | 0 | 0 |
| library/random | 1 | 8 | 8 | 100.0 | 1 | 0 | 0 | 0 | 0 |
| library/rbconfig | 5 | 13 | 30 | 43.3 | 2 | 3 | 0 | 0 | 0 |
| library/readline | 25 | 0 | 0 | 0.0 | 25 | 0 | 0 | 0 | 0 |
| library/resolv | 4 | 6 | 6 | 100.0 | 4 | 0 | 0 | 0 | 0 |
| library/ripper | 2 | 0 | 2 | 0.0 | 0 | 2 | 0 | 0 | 0 |
| library/rubygems | 2 | 2 | 2 | 100.0 | 2 | 0 | 0 | 0 | 0 |
| library/securerandom | 5 | 40 | 42 | 95.2 | 4 | 1 | 0 | 0 | 0 |
| library/shellwords | 1 | 7 | 7 | 100.0 | 1 | 0 | 0 | 0 | 0 |
| library/singleton | 7 | 14 | 14 | 100.0 | 7 | 0 | 0 | 0 | 0 |
| library/socket | 188 | 1275 | 1861 | 68.5 | 103 | 83 | 0 | 0 | 2 |
| library/stringio | 64 | 494 | 703 | 70.3 | 31 | 31 | 0 | 0 | 2 |
| library/stringscanner | 44 | 223 | 240 | 92.9 | 35 | 8 | 0 | 0 | 1 |
| library/syslog | 20 | 0 | 75 | 0.0 | 0 | 20 | 0 | 0 | 0 |
| library/tempfile | 10 | 42 | 45 | 93.3 | 7 | 3 | 0 | 0 | 0 |
| library/thread | 2 | 2 | 2 | 100.0 | 2 | 0 | 0 | 0 | 0 |
| library/time | 6 | 7 | 7 | 100.0 | 6 | 0 | 0 | 0 | 0 |
| library/timeout | 2 | 7 | 7 | 100.0 | 2 | 0 | 0 | 0 | 0 |
| library/tmpdir | 2 | 10 | 10 | 100.0 | 2 | 0 | 0 | 0 | 0 |
| library/uri | 105 | 93 | 97 | 95.9 | 102 | 3 | 0 | 0 | 0 |
| library/weakref | 5 | 7 | 9 | 77.8 | 3 | 2 | 0 | 0 | 0 |
| library/yaml | 9 | 0 | 0 | 0.0 | 8 | 1 | 0 | 0 | 0 |
| library/zlib | 42 | 109 | 148 | 73.6 | 24 | 18 | 0 | 0 | 0 |
| **TOTAL** | **2448** | **9408** | **14250** | **66.0** | 1616 | 786 | 0 | 1 | 45 |

**Honest total, main + widened: 25108 / 32624 reference examples (77.0%) over 3689 files.**

Widened crashes (6, Rust panics in library modules, reported to std3): core/env/element_set (setenv panic),
core/thread/fetch (conc.rs:389), library/stringio/ungetc (stringio.rs:261), library/stringscanner/scan_byte
(strscan.rs:129), core/io/sysread, library/monitor/synchronize. 39 timeouts: net-ftp x14, core/thread x8,
io copy_stream/foreach/popen/select, queue/sizedqueue pop, process spawn/status wait, file flock/open,
mutex lock, set flatten, socket tcpserver gets / sendmsg, io-wait, stringio readlines.

## Crashes, timeouts and aborts in round 8 (main set: 2 + 2)

- core/exception/frozen_error_spec hangs: the FrozenError message calls #inspect, which
  raises FrozenError again (runtime; reported to rt6 with a reproducer).
- core/kernel/require_spec times out: the `--disable-gems` / `--disable-did-you-mean`
  CLI options are missing (CLI; reported to cg5/cg6).
- language/break_spec aborts: `break` from a proc whose defining method is still active
  but whose receiving method returned must raise a rescuable LocalJumpError (runtime,
  exc.rs do_throw; reported to rt6).
- core/module/refine_spec aborts (not investigated this round).
- Fixed since round 5: Lazy chunk/chunk_while/slice_before/slice_when/slice_after/
  flat_map/to_enum (streaming Enumerators), Integer#**/pow/round on huge values,
  Range#minmax/step/to_a on endless/huge ranges, language/magic_comment_spec (CLI non-UTF-8
  argv; fixed by the CLI owner), core/kernel/exit_spec (SystemExit from a thread, std3),
  language/block/def/lambda_spec aborts (`|a = a|` read an uninitialized register).

## Top remaining failure causes (round 8, failing examples)

- 60 Encoding results differ: mostly String#encode/encoding_spec edge cases, interpolated
  and heredoc literals in non-UTF-8 sources, Proc#to_s, sprintf result encoding.
- 35 Encoding::CompatibilityError not raised: interpolation / Array#join / sprintf /
  gsub / insert / index with incompatible encodings (String#+, #<<, #concat do raise now).
- ~110 argument validation (Expected ArgumentError / TypeError ...).
- 19 SystemStackError on recursive arrays/hashes (runtime key_hash/key_eql; rt).
- 16 Hash.ruby2_keywords_hash? / ruby2_keywords_hash missing (needs a runtime flag).
- 15 private_constant not enforced / defined?(A::B) (runtime const lookup; rt6).
- 13 "given block not used" warnings (strict_unused_block) not emitted.
- language/constants_spec: constants assigned inside instance_exec blocks go to the
  singleton class (runtime cref; rt6) - cascades through ~35 examples.
- language/predefined_spec: $! / $@ fiber-locality, `$& = x` read-only when aliased,
  ARGF, $0 sets the process title.
