# JDRuby — Julia's Dream Ruby

A new implementation of the Ruby language, written in Rust. It targets Ruby 4.0,
runs real gems and C extensions, compiles hot code to native code, and has its
own low-pause garbage collector (JDGC).

> **Pre-release.** JDRuby runs Rails on Linux x86-64. See the
> [compatibility report](tests/rubyspec-status.md), [GC measurements](docs/jdgc.md)
> and [project site](https://jdruby-lang.org).

## What makes it different

- **CRuby's value representation.** Integers, `nil`, symbols and object
  pointers have the same bit layout as in CRuby, so real C extensions (json,
  sqlite3, nokogiri, bcrypt, msgpack, bigdecimal, date) compile against
  JDRuby's headers in `include/` and run natively instead of being emulated.
- **Three execution tiers.** Cold code runs in an interpreter over a register
  IR. Warm code is compiled in microseconds by a small hand-written x86-64
  baseline JIT. The hottest code goes through LLVM on a background thread.
  Compiled code assumes nobody redefined `Integer#+` or reopened a class; when
  someone does, execution drops back to the interpreter at the exact point, so
  monkey patching stays correct.
- **JDGC.** A generational Immix-style collector with thread-local bump
  allocation, incremental marking and background sweeping. The default
  budget for a marking slice is 40 µs. Actual pauses can be longer.
- **Allocation removal.** Objects that provably never leave a method are
  replaced by plain local values; objects that must exist are allocated inline
  with a pointer bump.
- **Direct native calls.** Calls into C libraries go through small
  LLVM-generated thunks rather than a generic FFI layer.
- **Rust all the way down.** A Cargo workspace of small crates; cryptography
  (OpenSSL API: RSA, EC, Ed25519, X.509, TLS client and server) is pure Rust.

## Where it stands

### Rails and JDGC

On December 18, 2026, a profile-guided JDRuby build served **72.8 requests/s**
in a Rails 8.1 development app on Linux x86-64. The previous PGO build
(`197edf6`) served 74.4 and CRuby 4.0.9 with YJIT served 67.8. Six local clients
sent four GETs per POST. These are medians of three runs per build.

Between JDRuby builds, peak server RSS went from 241 to 220 MiB. The p99
for HTTP requests went from 202.65 to 208.24 ms. JDGC pause p99 over the
server process went from 701 to 494 µs, including startup and heap walks.

In the separate allocation test, JDGC pause p99 measured 68 µs at
`LIVE_MB=500` and 68 µs at `LIVE_MB=2000`. See the [per-run results,
Go comparison and reproduction steps](docs/jdgc.md#measurements-on-december-18-2026)
for iteration latency, memory use and the cost of sweeping during allocation.

### Ruby 4.0 compatibility

On December 18, 2026, JDRuby passed **32,867 examples** across 3,689
selected ruby/spec files on Linux x86-64. The [compatibility report](tests/rubyspec-status.md)
also gives the historical score of 32,624 out of 32,624. It caps each file
at the number of passing examples on the reference CRuby. Both selections
reached 100% within that scope.

The differential tests also matched CRuby 4.0.9 on 363 language files and
253 standard library files in all three execution tiers, with and without
GC stress and verification.

The generated Rails 8.1 app installed its gems, ran generators, passed 19
tests with 43 assertions and served requests. [Gem and application test
suites](tests/gems-status.md) still have gaps. [Ractors](docs/ractors.md)
share a VM thread and `GC.compact` keeps objects in place.

### Earlier microbenchmarks

On December 15, 2026, we ran `tools/bench.py --runs 5` on a shared
32-vCPU x86-64 Linux machine. The table reports the best wall time of
five runs, including startup. The runner checked the output against CRuby.

| Benchmark | JDRuby | CRuby 4.0.9 + YJIT | Ratio | Peak memory (JDRuby / CRuby) |
|---|---|---|---|---|
| mandelbrot | 0.132 s | 2.157 s | 0.06x | 85 / 14 MB |
| loop_int | 0.121 s | 1.740 s | 0.07x | 77 / 14 MB |
| loop_float | 0.124 s | 1.378 s | 0.09x | 77 / 14 MB |
| fannkuch | 1.045 s | 5.126 s | 0.21x | 100 / 15 MB |
| alloc | 0.309 s | 1.390 s | 0.22x | 90 / 15 MB |
| block_yield | 0.218 s | 0.810 s | 0.27x | 80 / 15 MB |
| method_call | 0.217 s | 0.634 s | 0.34x | 82 / 15 MB |
| nbody | 0.850 s | 1.696 s | 0.50x | 99 / 15 MB |
| ivar | 0.439 s | 0.748 s | 0.59x | 87 / 15 MB |
| spectral_norm | 0.636 s | 0.970 s | 0.66x | 88 / 15 MB |
| array_ops | 0.548 s | 0.824 s | 0.66x | 140 / 85 MB |
| hash_ops | 0.837 s | 1.213 s | 0.73x | 154 / 87 MB |
| binary_trees | 0.447 s | 0.566 s | 0.79x | 149 / 26 MB |
| fib | 0.053 s | 0.062 s | 0.85x | 80 / 15 MB |
| string_build | 0.247 s | 0.255 s | 0.97x | 168 / 64 MB |

JDRuby used more memory than CRuby on these small programs. Loading LLVM
for the first hot method and reserving space for new objects both contribute
to the difference.

## Layout

```
crates/
  jdruby-abi       values, object layout, frames, the contract with compiled code
  jdruby-gc        JDGC, the garbage collector
  jdruby-syntax    front end (Prism)
  jdruby-ir        HIR, the register-based intermediate representation
  jdruby-lower     AST to HIR
  jdruby-opt       inlining, scalar replacement, type-specialised loops
  jdruby-interp    tier 0 interpreter, tiering policy, baseline translator
  jdruby-baseline  x86-64 assembler for the baseline JIT
  jdruby-codegen   LLVM back end
  jdruby-runtime   object model, dispatch, classes, exceptions, fibers, threads
  jdruby-core      core classes and the Rust parts of the standard library
  jdruby-native    native calls (Fiddle/FFI-compatible API)
  jdruby-capi      the Ruby C API for extensions
  jdruby           the `jdruby` command line and ahead-of-time driver
include/           C headers for extensions
lib/               Ruby parts of the standard library and JDRuby-specific code
tests/             differential tests, gem and Rails tests, status files
bench/             benchmarks and GC measurements
docs/adr/          architecture decision records
brand/             logo, colours, typography
```

## Building

The full runtime has been built and tested on Linux x86-64. It requires
Rust 1.85 or newer, LLVM 18 (development files and the shared library)
and a C compiler for building C extensions.

```sh
export LLVM_SYS_181_PREFIX=/usr/lib/llvm-18
cargo build --release
./target/release/jdruby -e 'puts RUBY_DESCRIPTION'
```

The standard library files that JDRuby does not ship itself are read from a
CRuby 4.0 `lib` directory; point `JDRUBY_LIB` at it together with this
repository's `lib/` (see `lib/README.md` for the load path).

Running tests needs a reference CRuby 4.0 to compare against:

```sh
python3 tools/conform.py --impl target/release/jdruby --ref /path/to/ruby
python3 tools/bench.py --impl jd=target/release/jdruby
```

`tests/README.md` describes the test and benchmark tools.

Useful switches:

| Variable | Effect |
|---|---|
| `JDRUBY_TIER=0` / `1` / `2` | interpreter only / tiered (default) / compile eagerly |
| `JDRUBY_BASELINE=0` | turn the baseline JIT off |
| `JDRUBY_GC_STATS=1` | print collector statistics and pause percentiles at exit |
| `JDRUBY_GC_SLICE_US=40` | target incremental marking work per slice, in microseconds |
| `JDRUBY_GC_SLICE_KB=0` | schedule the next slice on the next allocation slow path |
| `JDRUBY_MEM_STATS=1` | print a memory breakdown at exit |
| `JDRUBY_GC_STRESS=1`, `JDRUBY_GC_VERIFY=1`, `JDRUBY_GC_CHECK=1` | collector stress and self-checking modes |
| `JDRUBY_GC_MEMLIMIT=256m` | soft RSS target for the nursery controller, subject to the live set and non-GC memory |
| `JDRUBY_GC_CONCURRENT=1` | experimental concurrent marking, with a fallback to paused slices if the process barrier fails |
| `JDRUBY_RELEASE_HIR=0` | keep the compiler IR of run-once bodies (default: released, rebuilt from source if entered again) |
| `JDRUBY_PRECOMP=0` / `=path` | do not use / use this precompiled library (see below) |

## Building a standalone executable

`jdruby build` turns a script into one self-contained executable, like a
Rust binary: the app, every file it requires with a literal name, jdruby's
`lib/`, the stdlib files and C extensions it uses and the gems you name are
embedded (read-only, under `/jdruby-embedded/...`), linked with the
runtime, the interpreter and the baseline JIT. It needs no Ruby, no
`JDRUBY_LIB` and no libLLVM at run time (`ldd`: libc, libm, libgcc only).

```sh
jdruby build app.rb -o app                 # fast build: the main script is LLVM-compiled
jdruby build --release app.rb -o app       # -O3, and every required .rb file compiled too
jdruby build app.rb --with lib/ --strip    # embed a directory, strip symbols
GEM_HOME=... jdruby build app.rb --gem rack --gem msgpack
jdruby build app.rb --gemfile Gemfile      # every gem of Gemfile.lock
jdruby build --help
```

* Files loaded by computed names need `--with DIR`; embedded directories
  can be listed (`Dir.glob`, `Dir.children`, `Dir.each_child`,
  `Dir.entries`, `File.directory?`).
* Gems are taken from `GEM_HOME`/`GEM_PATH` (with their runtime
  dependencies, or the exact versions of `Gemfile.lock`); C extensions built
  by jdruby are embedded and written once to `$XDG_CACHE_HOME/jdruby-ext/`
  on first `require`. RubyGems itself is not booted (`Gem::Specification`
  queries do not work).
* `$0` is the embedded main script, so `if __FILE__ == $0` holds; `ARGV`,
  exit codes, signals and `at_exit` behave as with `jdruby app.rb`.
* `--release` reports its coverage (`N of M required files compiled ahead
  of time (F of G functions)`); a file that does not compile runs in the
  interpreter + baseline tier. Compiled objects are cached in
  `~/.cache/jdruby-build/` (`JDRUBY_BUILD_CACHE=0`: off), so rebuilding an
  app after a change recompiles only the changed files.

`jdruby build-lib` compiles all of `lib/` and the stdlib once into
`jdruby-precomp.so` next to the `jdruby` binary (about 3 minutes cold, 1482
files); `jdruby` then runs required library files from it instead of
lowering and interpreting them (a changed source file or another jdruby
build falls back to the source; `--interp`, TracePoint and Coverage never
use it).

## Roadmap

- Broader support for gems and dynamic loading in `jdruby build`.
- Lower memory use through heap sizing, promotion policy and smaller headers.
- Further validation of concurrent marking in JDGC.
- The rest of `ruby/spec` and of the Rails test suites.
- Optional static typing syntax that leaves ordinary Ruby untouched.
- A faster parser of our own.
- A Cargo-like project and package manager on top of RubyGems.

## Security

JDRuby's OpenSSL-compatible library is stricter than OpenSSL in a few places
on purpose; the list is in `lib/README.md` under "Security differences from
CRuby/OpenSSL". Please report security problems privately to the maintainers
rather than in a public issue.

## Name and affiliation

JDRuby stands for "Julia's Dream Ruby". It is an independent project and is
not affiliated with or endorsed by the Ruby core team.

## License

MIT, as declared in `Cargo.toml`.
