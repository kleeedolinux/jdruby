# JIT, interpreter, GC and memory techniques for JDRuby's weak areas

Date: 2026-12-15. Second pass, which supersedes the first.

This is a research plan, not a decision.

**How sources are marked.** Every claim about another system carries the URL I actually read in this pass. Claims I could not read are marked **UNVERIFIED**. Numbers in "expected gain" are my engineering estimates for JDRuby, not measurements.

**Repo status tags.** Each recommendation says whether it is **NEW**, **IN PROGRESS** (being worked on by a worker today), **PARTIAL** (some of it exists) or **EXISTS**. Every status comes from reading the repo; the file and line are cited.

## 0. Repo facts that change the plan (read before anything else)

1. **The optimising compiler is already out of process by default.** This is the most important finding of this pass.
   - `crates/jdruby-codegen/src/oop_server.rs` implements a compile server and `crates/jdruby-codegen/src/oop_link.rs` a minimal ELF linker. The parent emits textual IR, a child `jdruby --compile-server` runs LLVM, and the parent links the returned object itself. The server is "default on" and exits after 30 s idle.
   - The module's own measurement: libLLVM in-process costs about 53 MB; fib.rb peaks at 86 MB with in-process LLVM vs 19 MB interpreter-only.
   - The lead's measurement (80 MB peak of which 50 MB is the dlopened libLLVM) therefore means that in that run the parent process mapped libLLVM anyway. Possible causes:
     - (a) `JDRUBY_JIT_SERVER=0`;
     - (b) the in-process fallback. `crates/jdruby-codegen/src/lib.rs:449-458` sets `self.remote = false` **permanently on the first error** ("compiling in-process from now on");
     - (c) a non-Linux/x86-64 build, where the remote path is `#[cfg]`-ed out;
     - (d) another caller of an LLVM stub, since any stub call `dlopen`s libLLVM (`llvm_dl.rs`).
   - This is item #1 of the ranking: a cheap fix worth roughly 50 MB on exactly the program measured.
2. **Lazy libLLVM loading and text trimming exist.**
   - `crates/jdruby-codegen/src/llvm_dl.rs`: there is no DT_NEEDED on libLLVM; the first stub call `dlopen`s it.
   - `trim()` applies `MADV_DONTNEED` to the `r-xp` mappings only. Relocated data (about 5 MB) stays resident.
3. **mimalloc is already tuned.** `crates/jdruby/src/driver.rs:1630` `tune_malloc` turns arena eager commit off and sets the purge delay to 1 ms. mimalloc's defaults are eager-commit 2 and purge delay 10 ms (https://microsoft.github.io/mimalloc/group__options.html). The first pass's "allocator purge" item is therefore **EXISTS**.
4. **The old-space trigger is a fixed growth factor.** `crates/jdruby-gc/src/collect.rs:2288-2305` uses `JDRUBY_GC_OLD_FACTOR`, default 200%: a full cycle starts when used > 2 x the last live size. Adaptive tenuring (age one extra cycle, switching to promote-on-first-survival when survival exceeds 50%) is in `adapt_tenure`, same file.
5. **The object header is not large; the base object is.**
   - `Header` is 16 bytes, the same as CRuby's RBasic (`crates/jdruby-abi/src/object.rs`).
   - But every runtime object starts with `RBasic { h: Header, ivars: Value }`, which is **24 bytes** (`crates/jdruby-runtime/src/obj.rs:16-22`).
   - So String and Array bodies start at +24, the inline data at +40 (`buf.rs`). `RHash` is 24 + `HashData`, about 64 bytes (ent ptr, n, cap, idx ptr, mask, iter_lev, live, default, default_proc, cmp_id), followed by a separate entry-buffer object.
   - CRuby stores the shape id in the upper 32 bits of `flags` (https://raw.githubusercontent.com/ruby/ruby/master/shape.h). It keeps the ivars of non-T_OBJECT objects out of line, and the small-hash `ar_table` lives inside the object slot (https://raw.githubusercontent.com/ruby/ruby/master/internal/hash.h).
6. **Small hashes are already unindexed.** `crates/jdruby-runtime/src/hash.rs`: tables of up to 8 entries are scanned linearly by comparing a 32-bit `Entry::hash`. An entry is 24 bytes. CRuby's ar_table uses 16-byte pairs plus a 1-byte hint per entry, searched with SWAR (https://raw.githubusercontent.com/ruby/ruby/master/hash.c).
7. **Escape analysis exists but is narrow.**
   - `crates/jdruby-opt/src/escape.rs` sinks array literals read only by `.size`/`.length`/`.empty?`.
   - `crates/jdruby-opt/src/sroa.rs` scalar-replaces `NewObj` whose ivars are set once right after `new` (inlined `initialize`). It materialises at deopt exits, which is already "partial" in the PEA sense.
8. **The LLVM emitter uses few facts.**
   - Counted in `crates/jdruby-codegen/src/*.rs`: `!invariant.load` 14, `!prof` 52, `cold` 27, `alwaysinline` 10, `musttail` 1, `llvm.expect` 1.
   - Zero uses of `!tbaa`, `!range`, `!nonnull`, `noalias`, `dereferenceable`, `llvm.assume`, `nsw`, `nounwind`, `willreturn`, `memory(...)`, `!noundef`, `invariant.group`.
9. **Other things that already exist.**
   - An AOT-precompiled standard library: `jdruby-precomp.so`, loaded at start-up, `driver.rs:1230-1310`.
   - A two-way call cache (`cc`, `cc2`) in the baseline and LLVM tiers (`crates/jdruby-interp/src/baseline.rs:23`).
   - A constant cache in the interpreter (`crates/jdruby-interp/src/lib.rs:16`).
   - `Class#new` + `initialize` inlining in the LLVM tier (`crates/jdruby-opt/src/inline.rs:14`).
   - A TLAB bump for array literals in the baseline (`baseline.rs:18`).
   - Allocation statistics by kind and site (`crates/jdruby-gc/src/allocstats.rs`).
   - An incremental-update (Dijkstra) barrier with incremental slices on the mutator thread; its design is documented in `collect.rs:1-60`.
   - Iterators (`each`, `map`, `times`, ...) are Rust builtins (`crates/jdruby-core/src/{array,enumerable,numeric,range}.rs`).
   - Keyword arguments appear to travel as a hash at call sites (`crates/jdruby-lower/src/lib.rs:20` "args == [array, kwhash]"). This needs checking against the callee-side code.
10. **In progress according to the coordinator:** per-site frozen literal interning, lazy per-function lowering, age-2 promotion (tried: worse without further work), and `final`/`sealed` assumptions.

## 1. YJIT, ZJIT and CRuby: concrete mechanisms

### YJIT (from source)

- **Thresholds and budgets** (https://raw.githubusercontent.com/ruby/ruby/master/yjit/src/options.rs, https://raw.githubusercontent.com/ruby/ruby/master/doc/jit/yjit.md):
  - Call threshold 30, rising to 120 when the process has 40,000 ISEQs.
  - Cold threshold of 200,000 global calls.
  - `max_versions` 4 per block.
  - `--yjit-mem-size` 128 MiB, a soft limit covering code plus Rust-heap metadata.
  - `--yjit-exec-mem-size` has no default (no hard limit).
  - Code GC off by default. When on, it discards all code at the limit.
  - The docs recommend enabling YJIT only after boot.
- **Context and versioning** (https://raw.githubusercontent.com/ruby/ruby/master/yjit/src/core.rs):
  - In memory, `Context` is 56 bytes (`assert_eq!(size_of::<Context>(), 56)`). It tracks at most 8 stack temps and 8 locals, 5 register-mapped slots, a self type, a chain depth and an inline block.
  - `Type` is a 4-bit enum of 16 variants (Fixnum, Flonum, TString/CString, TArray/CArray, THash/CHash, ...).
  - Contexts are **stored compressed**. `Context::encode` writes a bit stream into a shared `BitVector` (grown 1.2x, not 2x), returning a u32 offset; offset 0 is the default context. 1024-entry encode and decode caches sit in front. Source comments say the cache saves "a few percent of memory".
  - `BranchStub { address, iseq, iseq_idx: u16, ctx: u32 }`. When a stub is hit, `branch_stub_hit` finds or compiles the target version and patches the branch. If the new block lands right after the branch, the branch becomes a fall-through.
  - `limit_block_versions` falls back to a generic context after `max_versions`.
  - `invalidate_block_version` patches the block's entry to an exit and re-stubs incoming branches. Frees are delayed.
- **Invariants** (https://raw.githubusercontent.com/ruby/ruby/master/yjit/src/invariants.rs):
  - Basic-operator redefinition, CME (method lookup) validity, single ractor, constant-name state (per ID), no singleton class for Array/Hash/String, and "no EP escape" (the frame's env never escaped, so locals can live in registers or the stack).
  - Each has dependency tables; invalidation is targeted per block.
- **Backend** (https://raw.githubusercontent.com/ruby/ruby/master/yjit/src/backend/ir.rs):
  - 59 LIR instructions and 9 operand kinds.
  - A linear-scan allocator over `live_ranges`, with a u32 register bitmap and **no spilling**: "Register spill not supported". Stack temps are spilled before C calls instead.
- **Codegen** (https://raw.githubusercontent.com/ruby/ruby/master/yjit/src/codegen.rs):
  - `getinstancevariable` is a shape-id compare (`cmp shape, expected`) plus a chain guard, then a load from the embedded slot or the heap fields. A megamorphic site or complex shape calls `rb_ivar_get`.
  - `opt_str_freeze` pushes the literal VALUE as an immediate, with no call (it needs the `BOP_FREEZE` assumption).
  - `dupchilledstring` calls `rb_ec_str_resurrect`, so it allocates.
  - `opt_aref`/`opt_aset`: the Array plus fixnum index path untags and calls `rb_ary_entry_internal`/`rb_ary_store`; the Hash path calls `rb_hash_aref`/`rb_hash_aset`. These are **calls, not inline probes**.
  - `opt_getconstant_path` embeds the cached constant value (`jit_putobject(asm, (*ice).value)`) under a constant-state invariant.
  - `gen_push_frame` writes 3 env words (cme, specval/block handler, frame type), then the CFP fields; the ISEQ callee sets the PC.
  - Blocks are passed as a tagged pointer to the captured block (`self|1` in the specval slot), not as a Proc.
  - Keyword args are reordered at compile time into the callee's layout, with `unspecified_bits` for missing optional keywords; no hash is built. Calls with more than 30 callee keywords, or 64 at the caller, are rejected.
  - Specialised codegen covers, among others: String `<<`/`[]`/`bytesize`/`getbyte`/...; Array `<<`/`length`/`empty?`; Hash `empty?`; Integer `==`/`succ`/`<<`/`[]`; Float `+ - * /`; `is_a?`, `respond_to?`, `block_given?`, `Thread.current`.
- **Memory** (https://railsatscale.com/2023-12-04-ruby-3-3-s-yjit-faster-while-using-less-memory/, https://railsatscale.com/2025-01-10-yjit-3-4-even-faster-and-more-memory-efficient/):
  - "Most of YJIT's memory goes to metadata, not machine code".
  - The cold threshold cut code plus metadata by about 20%.
  - Production PSS overhead was below 8% (3.3).
  - YJIT on Ruby 3.3 added 21% memory on average in benchmarks; 3.4 compresses contexts and accounts all metadata in `--yjit-mem-size`.
  - A glibc `malloc` retention anomaly was fixed by `malloc_trim` or jemalloc.
  - Per-ISEQ memory is not reported; only totals are (`context_data_bytes`, `yjit_alloc_size`, `inline_code_size`; https://raw.githubusercontent.com/ruby/ruby/master/yjit/src/stats.rs).
- **Papers.**
  - YJIT VMIL 2021 and MPLR 2023: ACM PDFs returned 403. Abstracts read via https://api.semanticscholar.org/graph/v1/paper/DOI:10.1145/3486606.3486781 and https://api.semanticscholar.org/graph/v1/paper/DOI:10.1145/3617651.3622982.
  - 2021: 15-19% speedups on sizeable benchmarks, fast warm-up.
  - 2023: YJIT beats the interpreter, uses less memory and warms faster than JRuby and TruffleRuby, and speeds up production StoreFront Renderer.
  - Body numbers are UNVERIFIED.
- **Production numbers** (https://railsatscale.com/2023-09-18-ruby-3-3-s-yjit-runs-shopify-s-production-code-15-faster/): Ruby 3.3 YJIT is 15% faster than the 3.3 interpreter on SFR.
- **Inlining rates** (https://railsatscale.com/2025-01-10-yjit-3-4-even-faster-and-more-memory-efficient/): 3.4 inlines 56-82% of C method calls but only 5-8% of Ruby calls.

### ZJIT

- **Design** (https://railsatscale.com/2025-05-14-merge-zjit/, https://raw.githubusercontent.com/ruby/ruby/master/doc/jit/zjit.md): a method-at-a-time SSA HIR plus LIR, fed by profiles from the interpreter.
- **Defaults** (https://raw.githubusercontent.com/ruby/ruby/master/zjit/src/options.rs):
  - Call threshold 30, of which the last 5 calls are profiled (profiling starts at 25).
  - exec mem 64 MiB, total 128 MiB.
  - Invalidate after 5 exits.
  - Max 4 versions per ISEQ.
  - Inline threshold of 30 callee bytecode units, inline budget of 200 caller HIR instructions.
- **Profiling** (https://raw.githubusercontent.com/ruby/ruby/master/zjit/src/profile.rs):
  - The interpreter's opcodes are rewritten into `zjit_*` profiling variants that record, per operand, `(class, shape id, flags)` into 8-bucket distributions. `getinstancevariable` records the shape only.
  - Block handlers are recorded as flags, not retained.
  - Storage is a sparse, sorted per-ISEQ vector, allocated exactly (to avoid Vec's round-up to 4).
  - When the countdown reaches 0, the plain opcode is restored, so profiling costs nothing afterwards.
- **Load/store elimination** (https://railsatscale.com/2026-03-18-how-zjit-removes-redundant-object-loads-and-stores/): block-local, keyed by (object, offset). Any instruction that can write objects flushes the cache. A `setivar` microbenchmark became more than 2x faster than YJIT.
- **Inlining through `Array#each`** (https://railsatscale.com/2026-07-28-the-inliner-is-yielding-benefits/): ZJIT inlines `Array#each`, which is written in Ruby, so the block call becomes a direct `InvokeBlockIseqDirect`. Each caller gets its own copy, which ZJIT uses instead of splitting.
- **Allocation fast path** (https://railsatscale.com/2026-09-01-zjit-gc-fastpath/): the GC bump-pointer fast path is inlined for NewHash, NewArray of 3 or fewer elements, object alloc and StringCopy. A three-element hash microbenchmark went from 117.2 to 66.4 ms (1.77x).
- **Register allocation** (https://railsatscale.com/2026-05-27-a-new-register-allocator-for-zjit/): a global linear scan on SSA (after Wimmer).
- **Production** (https://railsatscale.com/2026-10-09-zjit-is-now-as-fast-as-yjit/):
  - About as fast as YJIT.
  - JIT memory about 101 MiB vs YJIT's about 125 MiB, partly because YJIT retains all BBV contexts. ZJIT discards compiler type information after compiling.

### CRuby internals that keep it at about 14 MB and make operations cheap

- **Frames** (https://raw.githubusercontent.com/ruby/ruby/master/vm_core.h):
  - The control frame is 7 words: pc, sp, iseq, self, ep, block_code, jit_return.
  - The env holds 3 words below `ep`: me/cref, specval, flags.
  - A frame is pushed onto a preallocated VM stack, with no heap allocation.
  - `rb_iseq_constant_body` is limited to 160 bytes or less by a static assert.
  - The constant inline cache is `{entry*, const_path}`; an entry is `{flags, value, ic_cref, ractor_id}`.
- **Call caches** (https://raw.githubusercontent.com/ruby/ruby/master/vm_callinfo.h):
  - A call cache holds `{flags, klass (weak), cme, call_ handler, aux (attr: shape id + index)}`.
  - Caches are kept in **per-class cc tables**, so call sites share them.
  - Invalidation sets `klass = Qundef`.
  - There is a shared immutable empty cc.
- **Shapes** (https://raw.githubusercontent.com/ruby/ruby/master/shape.h):
  - A 32-bit shape id in the top half of `flags`: 19 bits of index, 7 bits of embedded capacity, plus complex, frozen, has-object-id and layout bits.
- **Variable-width allocation** (https://shopify.engineering/ruby-variable-width-allocation):
  - Size pools (originally 40/80/160/320/640 bytes).
  - Embedded strings of up to 615 bytes, arrays up to 78 elements, objects up to 78 ivars.
  - Heap pages went from 16 KB to 64 KB.
  - railsbench 2.1% faster, psych-load 9.8% faster.
- **Current GC defaults** (https://raw.githubusercontent.com/ruby/ruby/master/gc/default/default.c):
  - 12 heaps with slots of 32-1024 bytes and 64 KiB pages.
  - Initial heap 2.5 MiB.
  - Growth factor 1.8; free-slot ratios min 0.20, goal 0.40, max 0.65.
  - Old-object limit factor 2.0, promotion age 3.
  - malloc limit 16-32 MB (x1.4), oldmalloc 16-128 MB (x1.2).
  - Empty pages are released.
- **Strings** (https://raw.githubusercontent.com/ruby/ruby/master/include/ruby/internal/core/rstring.h, https://raw.githubusercontent.com/ruby/ruby/master/string.c):
  - RString is `{basic, len, union{heap{ptr, capa|shared}, embed ary}}`. Embedded capacity = slot size minus the `as.embed.ary` offset.
  - Substrings and dups over 256 bytes share their buffer instead of copying.
  - The fstring table is a concurrent set (initial size 8192) keyed by bytes plus encoding. Entries are removed when the string dies.
  - Chilled literals warn on their first mutation.
- **Instructions** (https://raw.githubusercontent.com/ruby/ruby/master/insns.def):
  - `opt_str_freeze`/`opt_str_uminus` return the literal without copying.
  - `dupstring`/`dupchilledstring` copy.
  - `opt_newarray_send` (min/max/hash/include?/pack) and `opt_duparray_send` (include?) avoid allocating the array.
  - `opt_new` allocates inline and calls `initialize` from the call site. Ruby 3.5 numbers (https://railsatscale.com/2025-05-21-fast-allocations-in-ruby-3-5/): 1.8x faster without YJIT and 2.3x with it; with 3 keyword args, 3x and over 6.5x; ISEQ size +0.5%.
- **Small hashes** (https://raw.githubusercontent.com/ruby/ruby/master/internal/hash.h, https://raw.githubusercontent.com/ruby/ruby/master/hash.c):
  - ar_table holds up to 8 pairs inline in the object slot, with an 8-byte hint word (one byte per entry) searched by SWAR.
  - It converts to st_table when full, or when `#eql?`/`#hash` mutate the table.
- **Lazy ISEQ loading** (https://raw.githubusercontent.com/ruby/ruby/master/compile.c): the ISeq binary format supports lazy loading (`USE_LAZY_LOAD`). A placeholder ISEQ is completed by `rb_ibf_load_iseq_complete`.
- **Core iterators in Ruby.**
  - `Array#each/map/select/find` are written in Ruby inside a `with_jit` block (https://raw.githubusercontent.com/ruby/ruby/master/array.rb).
  - `Integer#times` is Ruby with `Primitive.attr! :inline_block, :always_inline` (https://raw.githubusercontent.com/ruby/ruby/master/numeric.rb).
  - So the JITs see the loop and the `yield`. JDRuby's equivalents are Rust builtins.
- **Cost of generated methods** (https://railsatscale.com/2026-11-09-metaprogramming-on-a-budget/):
  - 20,000 `class_eval`-generated attribute methods cost about 10 MB (ISEQ plus a path array each, about 500 bytes per method).
  - Sharing one ISEQ across classes via `define_method(name, CACHE.instance_method(name))` makes it O(unique columns).
  - Active Record generates 21 methods per column, so about 100 MB was estimated.

### What JDRuby could do that YJIT and ZJIT do not

- AOT executables and a precompiled standard library: these EXIST.
- Scalar replacement across inlined `initialize`: EXISTS.
- Typed unboxed bodies from annotations: EXISTS.
- An optimising backend far stronger than either JIT's LIR. LLVM is underfed (section 5).
- A compile server, so the optimiser costs the parent process nothing. No Ruby JIT does this; OpenJ9 JITServer does (section 2.1).

## 2. Memory (priority 1)

The lead's trivial hot loop peaks at 80 MB RSS: 50 MB libLLVM, 16 MB Rust heap, 1 MB GC heap and about 13 MB of binary, stacks and other mappings. Interpreted, it peaks at 19 MB. CRuby with YJIT peaks at 15 MB.

### 2.1 Getting the optimising compiler out of the process

| Option | What it is | Trivial-hot-loop parent RSS (estimate) | Compile latency | Complexity | Main risks | Evidence |
|---|---|---|---|---|---|---|
| (a) Compile server | Parent emits IR text over a pipe; the server returns a relocatable object; the parent maps and links it. **EXISTS** (`oop_server.rs`, `oop_link.rs`). | About 20-24 MB: the 19 MB interpreter baseline plus code, IR buffers and the linker. The server's own RSS (about 60-70 MB, UNVERIFIED for JDRuby) is a separate process that exits after 30 s idle. It still counts against a container cgroup while alive. | Adds IPC plus process spawn on the first compile (one-off ms); the background compile is unchanged. | Done. Remaining work: make it robust and the default everywhere. | Deopt metadata and symbol tables must travel in the object (already solved by `oop_link`: `jd_rt_*` and deopt-entry symbols are resolved by the parent). Embedded absolute addresses of metas/caches inside IR text are fine for (a) because the same process consumes the object. Fork is handled (pid check). Permanent fallback to in-process LLVM after one error (`lib.rs:456`) silently brings back the 50 MB. | OpenJ9 JITServer: up to 62% less memory, 77% less CPU, 87% faster warm-up (USENIX ATC'22 abstract, https://www.usenix.org/conference/atc22/presentation/khrabrov). LLVM ORC supports a JIT process separate from the executor (https://llvm.org/docs/ORCv2.html, https://llvm.org/docs/JITLink.html). |
| (b) Persistent on-disk code cache keyed by source + build hash | Store the server's objects; later runs map them without compiling. **PARTIAL**: `jdruby-precomp.so` does this for the standard library at build time (`driver.rs:1238`), keyed by `exe_id` and the source hash. | Second run: about 20 MB with no server at all. First run: as in (a). | Zero on a hit. | M. Absolute addresses embedded in IR (metas, call caches, interned symbols) must become symbolic relocations, which `precomp` already had to do. Speculation assumptions must be re-validated at load time. | Stale profile-driven code (speculation must be re-checked at install); cache invalidation; disk use. | V8 code cache stores bytecode, not optimised code (https://v8.dev/blog/code-caching-for-devs). Julia 1.9 pkgimages cache native code: CSV TTFX 11.66 s to 0.08 s, with precompile time +10-50% (https://julialang.org/blog/2023/04/julia-1.9-highlights/). OpenJ9 keeps AOT code in the shared classes cache (https://eclipse.dev/openj9/docs/aot/, numbers not on that page). HHVM Jump-Start shares profiles: warm-up capacity loss -54.9%, steady state +5.4% (https://research.facebook.com/publications/hhvm-jump-start-boosting-both-warmup-and-steady-state-performance-at-scale/). Android ART feeds JIT profiles to `dex2oat` AOT (https://source.android.com/docs/core/runtime/jit-compiler). |
| (c) Statically linked, trimmed LLVM | Link only the X86 target and the used components with `--gc-sections` (LTO optional). | UNVERIFIED. My estimate is 35-55 MB peak, because the text pages that compiling touches are still faulted in. Trimming mainly removes the *relocated data* (static linking means no dynamic relocations) and the unused targets. | Same as today. | M, plus build-system work. Every release binary grows. | Build complexity; does not solve the problem, only shrinks it. | `LLVM_TARGETS_TO_BUILD` and `LLVM_BUILD_LLVM_DYLIB` documented at https://llvm.org/docs/CMake.html (no size numbers). `-Bsymbolic-functions` on libLLVM.so made a clang build 15% faster by avoiding interposition (https://maskray.me/blog/2021-05-16-elf-interposition-and-bsymbolic); no RSS number found. |
| (d) Cranelift in-process as tier 2, LLVM only for AOT `--release` | A Rust crate, no libLLVM. | About 22-30 MB (UNVERIFIED: Cranelift's library and compile-heap size were not measured). | About 10x faster compile than LLVM (WAVM); code about 14% slower than LLVM and about 2% slower than V8 TurboFan (Cranelift README, citing Fig. 22 of https://arxiv.org/abs/2011.13127; https://raw.githubusercontent.com/bytecodealliance/wasmtime/main/cranelift/README.md). | L: a second backend for the HIR, its own deopt maps, no LLVM inliner or SROA (JDRuby's own passes would have to do more). | Losing LLVM's mid-level optimiser (GVN, LICM, instcombine, loop opts) on hot loops. | JSC replaced LLVM with B3 in FTL: about 4.7x faster compile with roughly equal code quality (https://webkit.org/blog/5852/introducing-the-b3-jit-compiler/). rustc's Cranelift backend: full debug build 49.9 s vs LLVM's 54.6 s on one project (https://blog.rust-lang.org/inside-rust/2020/11/15/Using-rustc_codegen_cranelift/). |
| (e) Higher thresholds, so short programs never load it | Keep the compiler cold for short runs. | 19 MB if nothing reaches tier 2. | Delays tier 2. | S. | A hot loop reaches 100,000 back edges in milliseconds, so this only helps programs that end early. It also costs peak speed on medium runs. | YJIT raises its threshold to 120 for large apps and uses a cold threshold (https://raw.githubusercontent.com/ruby/ruby/master/yjit/src/options.rs). JSC tiers: LLInt 500 points, Baseline to DFG 1000, DFG to FTL 100,000 (https://webkit.org/blog/10308/speculation-in-javascriptcore/). |

**Recommendation.**

1. Fix (a) so that the parent process never maps libLLVM in production:
   - Treat a failed server request as "stay in baseline" and retry later, not as a permanent in-process fallback.
   - Make in-process LLVM opt-in.
   - Log once when libLLVM gets mapped.
   - Confirm on the lead's hot loop with `/proc/<pid>/smaps` before and after.
2. Then extend the existing `precomp` path into (b) for user code and gems, which removes even the server on warm runs.
3. Keep (d) as the strategic option. It also gives a much faster mid-tier (section 5).
4. (c) and (e) are not worth their cost once (a) works.

### 2.2 Heap sizing

- **Live-size growth already exists.** Today's fixed old factor of 200% is Go's GOGC rule with GOGC=100 (target = live + (live + roots) x GOGC/100; https://go.dev/doc/gc-guide).
- **MemBalancer: replace the fixed factor with the square-root rule.**
  - Rule: **M = L + sqrt(L x g / (c x s))**, where L is live bytes after a major GC, g the allocation rate, s the GC speed and c a tuning constant.
  - g and s are exponentially smoothed: alpha_g 0.95 with a 1 s heartbeat; alpha_s 0.5.
  - Results: -16% memory at equal GC time on web pages, or up to -30% GC time at equal memory (https://arxiv.org/abs/2204.10455; the formula and smoothing constants were read from the PDF).
  - V8's heap controller instead uses F = R(1-MU)/(R(1-MU)-MU) with R = gc_speed/mutator_speed and a target mutator utilisation MU (https://raw.githubusercontent.com/v8/v8/main/src/heap/heap-controller.cc).
  - Why it fits JDRuby: a program with a small live set and a low allocation rate gets a tight heap, while allocation-heavy phases get room. This is exactly the "85 MB heap for a much smaller live set" symptom, with no pause impact: the rule changes *when* cycles start, not how long slices are.
  - Status: PARTIAL (fixed factor). Gain: -10 to -25% old-space peak at equal GC CPU (med). Measure peak heap and GC CPU on binary_trees and Rails boot. Cost S.
- **Soft memory limit.** Go's GOMEMLIMIT makes the GC run more often near a cap, with a roughly 50% GC CPU cap against thrashing (https://go.dev/doc/gc-guide). It is useful for servers in containers. NEW. Cost S.
- **Promotion.**
  - V8 promotes after surviving 2 scavenges (https://v8.dev/blog/trash-talk). CRuby promotes at age 3 (default.c).
  - JDRuby already ages once, adaptively. The coordinator reports that age-2 alone was worse; the likely reason is that young pauses re-trace survivors.
  - Sticky-mark-bit generational Immix (which JDRuby uses) and LXR treat this differently: LXR uses reference counting for young objects (https://www.steveblackburn.org/pubs/papers/lxr-pldi-2022.pdf, read via PDF extraction).
  - I would not invest further here before the MemBalancer rule, which attacks the same overshoot from the trigger side.

### 2.3 Object and runtime layout (memory per object)

- **M-LAYOUT-1: drop the `ivars` word from RBasic for non-Object kinds.**
  - Every String, Array, Hash, Float (heap), Range, Proc, Env, Exception and so on pays 8 bytes for a spill-ivar pointer that is almost always empty.
  - CRuby keeps such ivars out of line, with a flag; the flag already exists in JDRuby as `FL_EXIVAR`.
  - Saves 8 bytes per object: a 40-byte embedded empty String goes to 32 bytes; a heap Float from 32 bytes to 24.
  - Status NEW. Gain: -5 to -15% heap on string, array and hash-heavy programs (med). Measure with `JDRUBY_ALLOC_STATS` bytes by kind before and after.
  - Cost M: it touches the C API ivar paths, the JIT ivar fast paths and every `owner+40` offset in `buf.rs`. Risk: medium.
- **M-LAYOUT-2: Hash diet.**
  - (i) Move `default`, `default_proc`, `iter_lev`, `cmp_id` and `live` into flag bits plus an optional side record. CRuby's RHash is `{basic, ifnone}` plus the table inline (internal/hash.h).
  - (ii) Store up to 8 pairs inline in the Hash object as 16-byte pairs plus a 1-byte hint (ar_table), with no separate entry buffer object. That buffer object costs a 24-byte header plus capacity today.
  - (iii) For large tables, use 1, 2 or 4-byte indices (compact dict). CPython's compact dict saves 30-95% depending on fill; a three-item example goes from 192 to 80 bytes (https://mail.python.org/pipermail/python-dev/2012-December/123028.html).
  - Status PARTIAL (unindexed small tables exist). Gain: -40 to -60% bytes per small Hash, fewer allocations, faster small lookups (med). Cost M.
- **M-LAYOUT-3: share lowered code for identical generated methods.**
  - Hash the source text of `class_eval`/`module_eval` method bodies, plus their lexical context, and share the HIR, ops and metadata between identical bodies.
  - Rails generates tens of thousands of these. Shopify measured about 10 MB per 20,000 methods in CRuby, and estimated about 100 MB in Active Record without caching (https://railsatscale.com/2026-11-09-metaprogramming-on-a-budget/).
  - Status NEW. Gain: -5 to -20 MB on Rails (low-med; measure the HIR bytes of duplicate bodies at boot). Cost S-M.
- **M-META: lazy lowering and flushing of cold HIR.**
  - V8 flushes bytecode that has not run recently. Bytecode was about 15% of the heap. V8 also allocates feedback vectors lazily, after 1 KB of bytecode has executed. Together with other work this gave -18% heap on typical sites. Disabling feedback altogether cost 12% page load, hence lazy allocation rather than none (https://v8.dev/blog/v8-lite).
  - V8's preparser skips inner functions until they are called (https://v8.dev/blog/preparser).
  - Status: lazy lowering IN PROGRESS; flushing (drop HIR and ops of functions with no calls for N major GCs, re-lower from source) NEW. Gain: Rails -15 to -25 MB (high for the 22.6 MB of never-called HIR). Cost M.
- **M-ACCT: per-subsystem Rust-heap accounting.**
  - `allocstats.rs` covers GC objects only; the Rust heap (16 MB in the trivial loop, about 85 MB in Rails) is only a `mallinfo` total.
  - Add a counting global allocator with scoped tags (lowering, HIR, interpreter ops, metas, baseline code, codegen IR text, symbol tables, C API).
  - Status PARTIAL. Needed before more cuts (high). Cost S.
- **M-JITBUDGET: a global budget for JIT code and metadata.**
  - YJIT's `--yjit-mem-size` 128 MiB counts code plus metadata; ZJIT caps 64 MiB of code within 128 MiB total.
  - Add a byte budget for baseline code plus metas, and stop compiling (or discard cold code) at the limit.
  - Status NEW. Gain: bounds the worst case (high). Cost S-M.
- **Pointer compression: rejected for now.** V8 reports -43% heap (https://v8.dev/blog/pointer-compression), but CRuby's 64-bit VALUE is the C extension ABI.
- **Compact 8-byte headers (HotSpot Lilliput) are a future option.**
  - HotSpot's compact header puts a 22-bit class id, a 31-bit hash, a 4-bit age and lock bits into one 64-bit word (https://raw.githubusercontent.com/openjdk/jdk/master/src/hotspot/share/oops/markWord.hpp).
  - JEP 450/519 savings numbers are UNVERIFIED (403 from openjdk.org and wiki.openjdk.org).
  - The C API exposes `RBasic.klass`, so JDRuby cannot drop the class word without breaking `RBASIC_CLASS`. Rejected for now.

## 3. Per-operation costs

- **S1. Frozen literal interning per site.** IN PROGRESS.
  - What CRuby does: deduplicates at compile time through the fstring set; `opt_str_freeze` pushes the VALUE (insns.def, string.c, codegen.rs).
  - Keep the per-site slot so that evaluation is a single load.
  - Gain: the literal operation becomes about 1 ns (high).
- **S2. String building.**
  - Presize interpolation buffers; append in place.
  - Cache the coderange (ASCII-only) in flag bits.
  - Share buffers for substrings and dups over 256 bytes (CRuby's `STR_COPY_MAX_EMBED_SIZE`).
  - Ropes are not the default. TruffleRuby ropes were 0.9x-9.4x as fast as byte arrays (https://chrisseaton.com/truffleruby/ropes-manlang.pdf, read via PDF extraction), but C extensions need flat `RSTRING_PTR`.
  - Status: PARTIAL/unknown (I did not audit the string builder). Gain 1.2-1.6x on interpolation (med).
- **H1. Inline hash probes in the baseline and LLVM tiers.**
  - YJIT *calls* `rb_hash_aref` (codegen.rs).
  - With a 1-byte-hint inline table (M-LAYOUT-2), a probe on a Symbol key is about 10 instructions: load the Symbol's hash (constant at compile time), SWAR-match the hints, compare the key.
  - Status NEW. Gain 1.3-2x on hash-heavy microbenchmarks (med). Cost M (after M-LAYOUT-2).
- **A1. Allocation-free array idioms.**
  - Mirror CRuby's `opt_newarray_send` (`[a, b].max`, `.min`, `.hash`, `.include?`, `pack`) and `opt_duparray_send` (`%w[..].include?(x)`) at lowering (insns.def).
  - JDRuby's `escape.rs` covers only `.size`/`.length`/`.empty?`.
  - Status PARTIAL. Gain: no allocation in common guards (high). Cost S.
- **C1. Constants and globals.**
  - The interpreter constant cache EXISTS. Keyed `final`/`sealed`/constant assumptions are IN PROGRESS.
  - YJIT embeds the constant VALUE under a per-name invariant (invariants.rs). Do the same in the baseline tier.
- **K1. Keyword arguments without a hash.**
  - YJIT reorders keywords into the callee's layout at compile time and uses an `unspecified_bits` bitmap (codegen.rs).
  - Ruby 3.5's `opt_new` showed that hash allocation dominated `new` with keywords: about 3x faster with 3 keywords without YJIT (https://railsatscale.com/2025-05-21-fast-allocations-in-ruby-3-5/).
  - JDRuby appears to pass a kwhash (lower/src/lib.rs:20). Status: probably NEW, verify. Gain 2-5x on keyword calls (med). Cost M.
- **B1. Iterators as inlinable Ruby/HIR prelude.** `each`, `map`, `select`, `find`, `times`, `each_with_index`, `upto`.
  - This is CRuby's own choice (array.rb `with_jit`, numeric.rb `Integer#times` with `inline_block`), and ZJIT inlines through it (inliner post).
  - Keep the Rust builtins for the interpreter tier (they are faster there) and switch per tier: the HIR version goes to the baseline and LLVM tiers.
  - Status NEW. Gain 2-5x on block-heavy loops in tier 2 (med). Cost M.
- **E1. Exceptions as control flow.**
  - Lazy backtraces: capture the frame chain and build strings only on demand. V8 builds source positions lazily, only on stack trace (https://v8.dev/blog/v8-lite).
  - `raise`/`rescue` within one compiled function becomes a jump.
  - Status unknown, NEW. Cost M.
- **D1. `send`, `respond_to?`, `method_missing`.**
  - YJIT has specialised codegen for `respond_to?` (codegen.rs).
  - Add a (class, symbol) inline cache at `send` sites with a constant symbol, and a global megamorphic cache. Rails moved away from `public_send` in generated methods, which made one call 4.6x faster under YJIT (https://railsatscale.com/2026-10-21-rails-is-a-jit-compiler/). That shows how costly uncached dynamic sends are.

## 3b. Producing less garbage

- **G-PEA. Generalise `sroa.rs` into partial escape analysis.**
  - The PEA paper (Stadler et al., CGO 2014) tracks virtual objects per branch and materialises an object only on the path where it escapes. It reports up to 58.5% less allocated memory and up to 33% faster on DaCapo, ScalaDaCapo and SPECjbb (https://ssw.jku.at/Research/Papers/Stadler14/Stadler2014-CGO-PEA.pdf, read via PDF extraction).
  - Extensions JDRuby needs:
    - mutable ivars (not just set-once);
    - small Array and Hash literals (TruffleRuby's small-structure work removes them entirely when they do not escape; https://chrisseaton.com/truffleruby/small-data-structures/);
    - heap Float boxes;
    - block environments and Procs that do not escape.
  - LuaJIT's allocation sinking is the same idea for traces. Sinkable allocations are tables or cdata with constant-key stores; snapshots record slot-to-IR maps; `snap_unsink` re-allocates and replays the stores on exit (https://raw.githubusercontent.com/LuaJIT/LuaJIT/v2.1/src/lj_opt_sink.c, https://raw.githubusercontent.com/LuaJIT/LuaJIT/v2.1/src/lj_snap.c). The LuaJIT wiki returned a TLS error, so I used the source instead.
  - Status PARTIAL. Gain -20 to -50% allocation on object-heavy hot loops (med). Cost M-L. Prerequisites: deopt metadata for virtual objects (ADR-0003, which exists).
- **G-ENV. Avoid env, Proc and Binding allocation.**
  - YJIT tracks a "no EP escape" invariant, so locals stay in the frame unless a block or binding captures them (invariants.rs).
  - Allocate an env only when a block actually escapes. A block passed down the stack is a pointer to the caller frame plus the code (YJIT's `self|1` block handler).
  - Status unknown (the interpreter uses real env slots). Audit with `JDRUBY_ALLOC_STATS` by kind (`Env`, `Proc`). NEW.
- **G-ARGS. No argument arrays or keyword hashes.** See K1, plus splat-free fast paths. YJIT records splat lengths in its profiles (ZJIT profile.rs).
- **G-NEW. Inline allocation everywhere.**
  - ZJIT's inlined bump allocation gave 1.77x on hash allocation (gc-fastpath post).
  - JDRuby's baseline bumps only for array literals (baseline.rs:18). Extend it to Hash, String copy, Object and Range.
  - Also embed TypedData payloads. CRuby's embedded TypedData made `Time.now` about 80% faster (https://railsatscale.com/2025-06-03-implementing-embedded-typeddata-objects/).
  - Status PARTIAL. Cost S-M.
- **G-FUSE. Iterator fusion.** Once B1 lands, `map.select.sum` chains inline into one loop, and PEA removes the intermediate arrays. TruffleRuby does this implicitly through partial evaluation (UNVERIFIED as a general claim).

## 4. Calls and inline caches (13 ns vs 3 ns)

- **CALL1. One frame layout for the interpreter and the baseline tier, and direct calls.**
  - The Sparkplug design: compile from bytecode in one pass, keep the interpreter's frame layout, cache the feedback vector in a frame slot. Gains: +41-45% on benchmarks over the Ignition interpreter (https://v8.dev/blog/maglev) and 5-15% main-thread time (https://v8.dev/blog/sparkplug).
  - SpiderMonkey's Baseline Interpreter shares frames and inline caches with the Baseline JIT. Its start-up cost is 10x or more lower than compiling; Google Docs load went from 901 to 676 ms (https://hacks.mozilla.org/2019/08/the-baseline-interpreter-a-faster-js-interpreter-in-firefox-70/).
  - JDRuby already shares frames between tiers (interp lib.rs header). The remaining gap is likely argument marshalling and the generic trampoline (`tramp`).
  - Measure with a perf annotate of a baseline-to-baseline call.
  - Status PARTIAL. Gain 13 ns to 5-7 ns (med). Cost M.
- **CALL2. Per-call-kind stubs** (positional only; with optionals; with kwargs; cfunc), as YJIT does (`gen_send_iseq`/`gen_send_cfunc` with exit counters per rejected kind; codegen.rs). NEW/PARTIAL. Cost S-M.
- **CALL3. Polymorphic inline caches up to 4 entries, then a shared per-class cache.**
  - CRuby shares call caches per class (vm_callinfo.h).
  - Dart's AOT "switchable calls" go monomorphic, then single-target class-id range, then linear IC, then megamorphic dictionary (https://mrale.ph/dartvm/).
  - Deegen chains IC stubs and puts one inline "slab" case in the fast path, worth about 4% (https://sillycross.github.io/2023/05/12/2023-05-12/).
  - Status PARTIAL (2-way). Cost S.
- **CALL4. Blocks as a tagged frame pointer.** See G-ENV.

## 5. Tiering, profiles, mid-tier, and a smarter optimising compiler

- **T1. Profiles from tier 0 and tier 1 drive LLVM speculation.**
  - ZJIT: 5 profiled calls, `(class, shape)` distributions per operand, then the opcode is restored (profile.rs).
  - Warp builds MIR straight from the CacheIR stubs of the baseline inline caches. Google Docs load got about 20% faster, Speedometer 10-12%, JS memory -8% (https://hacks.mozilla.org/2020/11/warp-improved-js-performance-in-firefox-83/).
  - JSC value profiles keep the last value seen plus the value that caused an exit. A DFG speculation must succeed more than 99.94% of the time to pay off: about 1.5 ns gained per hit vs about 2,500 ns per exit (https://webkit.org/blog/10308/speculation-in-javascriptcore/).
  - .NET 8 dynamic PGO: an instrumented tier, reservoir type sampling (32 entries) and guarded devirtualisation. One delegate benchmark dropped from 16.5 us to 2.3 us (https://devblogs.microsoft.com/dotnet/performance-improvements-in-net-8/).
  - For JDRuby: the `cc`/`cc2` call caches and ivar slot caches *are* the profile. Export, per call site, the receiver class(es) and target method; per ivar site, the shape; per arithmetic op, the operand-type bits (add a byte of seen-types to each op). The LLVM tier then emits guards plus the specialised code, or registered assumptions (ADR-0003).
  - Exit policy: invalidate after N exits (ZJIT 5; JSC 100 x 2^R).
  - Status NEW (`jdruby-opt/src/lib.rs:11-41` says the speculation is static and explains why). Gain 1.2-2x on polymorphic-but-stable code (med). Cost M.
- **T2. Speculative inlining with polymorphic splits; guarded devirtualisation.** Inline the top 1-2 targets behind a class guard, with a generic send otherwise (.NET GDV; ZJIT per-caller copies). This extends `inline.rs` beyond "unique method by name". NEW. Cost M.
- **T3. LLVM metadata JDRuby should emit.** Today it emits only `!invariant.load` and `!prof`; see section 0, item 8. Definitions are from https://llvm.org/docs/LangRef.html.
  - `!tbaa` with a tree that separates disjoint memory classes:
    - object header flags; class word; ivar slots per (class/shape, index); array element buffer; array length/capacity words; hash internals; frame and register array; env slots; method-serial and redefinition words; call-cache words.
    - Without TBAA, every runtime call or store forces reloading everything, so LICM and GVN of ivar and length loads across stores to other classes fail.
  - `!alias.scope`/`!noalias` (or `noalias` on params) for the interpreter-visible register array and frame. These are private to the function between calls.
  - `!range` on loads of tag bits and lengths (`len` within 0..2^31), and on `Kind` bytes.
  - `!nonnull`, `!dereferenceable(24)`, `!align 8` on loads of object pointers known to be heap objects after a type guard; `dereferenceable` lets LLVM hoist loads out of loops.
  - `!noundef` on loaded VALUEs.
  - `llvm.assume` with `align`/`nonnull`/`dereferenceable` operand bundles after guards.
  - `nsw` on untagged fixnum arithmetic once the overflow check has been proven or hoisted.
  - Function attributes on runtime-entry declarations:
    - `memory(argmem: read)` or `memory(none)` where true (e.g. pure `jd_rt_*` helpers);
    - `nounwind` (the runtime raises by longjmp/unwind? Verify before using);
    - `willreturn`, `nosync`, `nofree` where true;
    - `cold` plus `coldcc` (or `preserve_mostcc`) for slow paths, so the fast path keeps its registers.
  - Branch weights from the real profile (T1) instead of static guesses, plus `function_entry_count`.
  - `!invariant.group` for class words of objects (never change except via `singleton_class`, which deopts).
  - Status NEW. Gain 5-20% on LLVM-tier loops (low-med; check with `opt -passes=print<memoryssa>` and by counting loads remaining in hot loops). Cost S-M.
- **T4. Load/store elimination across calls through assumptions.**
  - ZJIT's LSE is block-local and flushes on any effectful call (load-store post).
  - With TBAA plus `memory(...)` attributes, LLVM's GVN does this for JDRuby, provided the runtime calls are correctly annotated.
  - Also hoist loop-invariant guards. LLVM does this when the guard reads memory LICM can prove invariant, which again needs TBAA and `invariant.load`.
- **T5. A fast mid-tier.**
  - Maglev compiles 10x slower than Sparkplug and 10x faster than TurboFan, using a CFG SSA with feedback and interpreter frame states for deopt (https://v8.dev/blog/maglev).
  - V8 left sea-of-nodes for a CFG (Turboshaft): compile time halved, 3x fewer L1 misses (https://v8.dev/blog/leaving-the-sea-of-nodes). So a CFG SSA, not sea-of-nodes.
  - Copy-and-patch: compile about 100x faster than LLVM -O0, code 14% faster than -O0 (https://arxiv.org/abs/2011.13127). Deegen's baseline compiles 19.1M bytecodes/s, at 91 bytes of code per bytecode (https://sillycross.github.io/2023/05/12/2023-05-12/). CPython's copy-and-patch JIT needs LLVM only at build time, uses 10-20% more memory, and is at parity with the specialising interpreter (https://peps.python.org/pep-0744/).
  - For JDRuby the cheapest real mid-tier is (d) Cranelift over the existing optimised HIR (section 2.1). Use the in-process copy-and-patch idea only if baseline call cost cannot be fixed by hand.
  - Status NEW. Cost L.
- **T6. Thresholds.** With T1 and T5 in place, lower tier 2 from 10,000 calls. YJIT and ZJIT use 30. JSC goes Baseline to DFG at 1000 points and DFG to FTL at 100,000 points (posts above).

## 6. Interpreter (cold code, Rails boot)

- **I1. Quickening with caches next to each op (PEP 659).**
  - Adaptive ops count executions, specialise, and de-specialise when their counter runs out; estimated 10-60% (https://peps.python.org/pep-0659/).
  - Deegen fuses the inline-cache "effect" into the opcode, so a cache hit costs two branches (https://sillycross.github.io/2022/11/22/2022-11-22/).
  - JDRuby's interpreter already has caches; quickening opcode *variants* is the step that is missing.
  - PARTIAL. Gain 1.2-1.6x (med). Cost M.
- **I2. Tail-call threaded dispatch.**
  - CPython 3.14's tail-call interpreter is 3-5% faster on pyperformance (geometric mean), with clang 19 or later and PGO (https://docs.python.org/3.14/whatsnew/3.14.html).
  - The protobuf parser that used musttail more than doubled throughput, but not from tail calls alone (https://blog.reverberate.org/2021/04/21/musttail-efficient-interpreters.html).
  - Rust's `become` is nightly-only and unstable. A commenter measured about 8% with `become` plus `extern "rust-preserve-none"` (https://github.com/rust-lang/rust/issues/112788).
  - Note: `preserve_none` was rejected for the *LLVM 18 JIT*, but nightly rustc ships a newer LLVM, so it is available to the *interpreter written in Rust* on nightly. Stable is the blocker.
  - Deegen's interpreter, which uses GHC calling convention tail calls, is 28-31% faster than LuaJIT's hand-written interpreter (Deegen posts; https://arxiv.org/abs/2411.11469).
  - NEW. Gain 3-10% (low-med). Cost M. Risk: nightly toolchain.
- **I3. Superinstructions from a measured opcode-pair profile of Rails boot.** Low gain (5-10%, low).
- **I4. A cheaper first tier for code that runs only once.** SpiderMonkey's Baseline Interpreter raised the Baseline JIT threshold from 10 to 100 (Firefox post). Keep the baseline threshold of 30 but skip it for functions with a single call during boot.

## 7. Start-up (Rails boot 1.04 s)

- **ST1. Cache of lowered code per file.**
  - Bootsnap made boot about 50-75% faster (Discourse 6 s to 3 s; Shopify core 25 s to 6.5 s). About 25% of the gain came from the compile cache and 75% from load-path caching. The cache key is a Ruby/compile-options digest plus the file size, an FNV1a-64 hash and mtime (https://raw.githubusercontent.com/Shopify/bootsnap/main/README.md).
  - CRuby's ISeq binary format supports lazy loading of ISEQs (compile.c).
  - For JDRuby: serialise the lowered HIR and ops (or only the top-level code plus lazy function stubs) per file, keyed like Bootsnap. Plus a load-path cache.
  - NEW (precomp covers only the standard library). Gain 20-40% of boot (med). Cost M.
- **ST2. Lazy function lowering.** IN PROGRESS; see M-META.
- **ST3. Encourage `autoload`.** 2000-file `require` took 176 ms vs under 1 ms with `autoload` (https://railsatscale.com/2023-01-12-how-to-load-code-efficiently-in-ruby/). Make sure JDRuby's `autoload` is truly lazy. Status unknown.
- **ST4. Heap snapshots.** Deferred (C-extension state). Dart's AppJIT/AppAOT snapshots are the reference (https://mrale.ph/dartvm/).

## 8. GC: pauses, barriers, concurrent marking

**Current design** (`collect.rs:1-60`):

- Young collections are stop-the-world with sticky mark bits.
- Full collections are incremental slices on the mutator thread with an incremental-update barrier.
- Termination rescans the roots.
- Marking is not concurrent, because trace hooks (Rust kinds, C `dmark`) read structures that the mutator changes without synchronisation.

**Published designs**

- **V8 concurrent marking** (https://v8.dev/blog/concurrent-marking):
  - A Dijkstra barrier made conservative and atomic, with no fence.
  - Workers *bail out* of objects that are hard to visit concurrently (code, hidden classes, weak collections). Those go to a bailout worklist that the main thread processes.
  - Layout changes go through "mark black + push to bailout list first".
  - Result: main-thread marking time -65-70%.
- **JSC Riptide** (https://webkit.org/blog/7122/introducing-riptide-webkits-retreating-wavefront-concurrent-garbage-collector/):
  - Non-moving, with **conservative stack scanning**, sticky mark bits, and the same barrier as the generational one (retreating wavefront: revisit the written object).
  - Termination via short synthetic stop-the-world slices (0.6 ms minimum pause).
  - Splay latency about 5x better; barrier overhead about 5% during collection and 0% otherwise.
  - Of all the published designs, this is the closest to JDRuby.
- **Go's hybrid barrier** (https://go.googlesource.com/proposal/+/master/design/17503-eliminate-rescan.md): Yuasa deletion plus Dijkstra insertion while the stack is grey. It removes the stack rescans, and the stop-the-world time could drop below 50 us. It needs the old value at every store, which JDRuby's barrier ABI does not pass (collect.rs:30).
- **LXR** (PLDI 2022, read via PDF):
  - A field-logging barrier with 1.6% mutator overhead drives coalescing RC, SATB concurrent tracing and remembered sets.
  - Throughput 4% over G1 and 43% over Shenandoah on 17 workloads.
  - Lucene: 7.8x the throughput of Shenandoah in a tight heap, with 10x better 99.99% latency.
- **Immix and conservative Immix.**
  - Immix improves total time 7-25% over canonical collectors and needs only 3% more memory than mark-compact, with 0.8% metadata (https://www.steveblackburn.org/pubs/papers/immix-pldi-2008.pdf).
  - Conservative roots retain less than 0.01% and pin 0.03% of objects; conservative Immix is within 2-3% of its exact counterpart (https://www.steveblackburn.org/pubs/papers/consrc-oopsla-2014.pdf).
  - So JDRuby's conservative stack scanning is not a memory problem.
- **MMTk** has `InitialMark`/`FinalMark` pauses for concurrent plans (https://raw.githubusercontent.com/mmtk/mmtk-core/master/src/plan/concurrent/mod.rs).
- **Go's pacer** targets 25% GC CPU and counts stacks and globals in the heap goal (https://go.googlesource.com/proposal/+/master/design/44167-gc-pacer-redesign.md).

**Recommendation**

- **GC1. Concurrent marking for "plain" kinds only, with a V8-style bailout worklist.**
  - Background threads trace objects whose layout they can read safely: Object with shape slots, the GC-owned Array/String/Hash buffers when length plus buffer are published in a safe order, Env, Proc.
  - Every C `dmark` object and every Rust kind with an unsafe layout goes to a bailout list traced in a mutator slice.
  - Keep the existing incremental-update barrier (Riptide shows that this is enough with a non-moving heap and conservative stacks).
  - Terminate with a short final slice, as today.
  - NEW. Gain: fewer and shorter slices on the mutator, p99 pause -30-60% (low-med). Cost L. Risk: memory-ordering bugs. Prerequisites: a buffer-publication protocol in `buf.rs`/`hash.rs` (store the new buffer, then the length, with release).
- **GC2. Barrier cost.**
  - Elide barriers on stores into objects allocated in the same compiled region (they are young). LuaJIT and JSC rely on this pattern; UNVERIFIED as cited numbers.
  - Card marking already exists for large arrays.
- **GC3. Bounded termination.** Cap roots rescanned per final slice by pre-scanning thread stacks incrementally (Go's motivation). PARTIAL.

## 9. Ranked top 20

Order is by (gain x confidence) / cost, with memory items first-class. Status key: EXISTS / PARTIAL / IN PROGRESS / NEW.

| # | Item | Area | Status | Expected gain (confidence) | Cost / risk | Confirming measurement |
|---|---|---|---|---|---|---|
| 1 | Make the compile server the only production path: no permanent in-process fallback, log when libLLVM is mapped, verify on the lead's hot loop (2.1a) | memory | PARTIAL (server exists, default on) | -50 MB on the hot loop, 80 to about 25 MB (high, if the run fell back) | S / low | `/proc/pid/smaps` libLLVM lines = 0; peak RSS |
| 2 | Per-subsystem Rust-heap accounting (M-ACCT) | memory | PARTIAL | Enabler for the 16 MB and 85 MB (high) | S / low | Tagged totals sum to `mallinfo` |
| 3 | MemBalancer square-root heap limit plus optional soft limit (2.2) | memory / GC | PARTIAL (fixed 200%) | -10 to -25% old-space peak at equal GC CPU (med) | S / low | binary_trees and Rails peak heap vs GC CPU |
| 4 | Frozen literal interning per site (S1) | ops | IN PROGRESS | Literal op to about 1 ns (high) | S | Microbenchmark |
| 5 | Lazy lowering plus cold-HIR flushing (M-META) | memory / boot | IN PROGRESS (lowering) / NEW (flush) | -15 to -25 MB Rails (high) | M | HIR bytes after boot |
| 6 | Allocation-free array idioms (`opt_newarray_send`-like) (A1) | ops / garbage | PARTIAL | Allocation removed in common idioms (high) | S | Alloc stats by site |
| 7 | Share lowered code for identical generated method bodies (M-LAYOUT-3) | memory | NEW | -5 to -20 MB Rails (low-med) | S-M | Duplicate-body bytes at boot |
| 8 | Global JIT code plus metadata budget (M-JITBUDGET) | memory | NEW | Bounded worst case (high) | S-M | Peak meta bytes in Rails under load |
| 9 | Drop the `ivars` word from RBasic for non-Object kinds (M-LAYOUT-1) | memory | NEW | -5 to -15% heap (med) | M / med | Bytes by kind |
| 10 | Hash diet: inline ar-style pairs, 1-byte hints, compact index (M-LAYOUT-2, H1) | memory / ops | PARTIAL | -40 to -60% bytes per small Hash; 1.3-2x lookups (med) | M | Hash microbenchmarks; Rails heap |
| 11 | LLVM metadata: TBAA, range, nonnull, dereferenceable, noalias, nsw, memory/nounwind attributes, coldcc (T3, T4) | compiler | NEW | 5-20% on tier-2 loops (low-med) | S-M / low | Loads left in hot loops; benches |
| 12 | IC/interpreter profiles to LLVM speculation; exit counting and recompile (T1) | compiler | NEW | 1.2-2x on polymorphic-stable code (med) | M | yjit-bench-like suite |
| 13 | Keyword args without a hash (K1, G-ARGS) | ops / garbage | probably NEW (verify) | 2-5x on keyword calls (med) | M | Keyword-call microbenchmark, alloc stats |
| 14 | Inline bump allocation for Hash, String, Object, Range in the baseline and LLVM tiers (G-NEW) | garbage / GC | PARTIAL | Up to 1.8x on allocation-heavy code (med) | S-M | ZJIT-style allocation microbenchmark |
| 15 | Partial escape analysis generalising `sroa.rs` (G-PEA) | garbage | PARTIAL | -20 to -50% allocation in hot loops (med) | M-L | Alloc stats, binary_trees |
| 16 | Ruby/HIR-prelude iterators with block inlining (B1) | ops / blocks | NEW | 2-5x on block loops in tier 2 (med) | M | each/map/times benches |
| 17 | Persistent code cache for user code and gems, extending `precomp` (2.1b) | memory / boot | PARTIAL | No compile server on warm runs; less warm-up (med) | M | Second-run RSS and time |
| 18 | Lowered-code cache per file plus load-path cache (ST1) | start-up | NEW | 20-40% of boot (med) | M | Rails boot time |
| 19 | Baseline call path: shared frame, direct call, per-kind stubs, 4-way PIC (CALL1-3) | calls | PARTIAL | 13 ns to 5-7 ns per call (med) | M | Call microbenchmark, perf annotate |
| 20 | Concurrent marking for plain kinds with a bailout worklist (GC1) | GC | NEW | p99 pause -30-60% (low-med) | L / high | Pause histogram |

Just outside the top 20:

- Cranelift as tier 2 with LLVM only for AOT (2.1d, T5): L cost, strategic.
- Quickening in the interpreter (I1).
- Tail-call dispatch on nightly (I2).
- Lazy backtraces (E1).
- Speculative polymorphic inlining (T2).
- Env/Proc avoidance audit (G-ENV): cheap to *measure*, so do the measurement now.

## 10. Rejected or deferred

- **Rejected in earlier internal research:** interaction nets; LLVM statepoints with tagged words; `preserve_none` in the LLVM 18 JIT. For the Rust interpreter it is available only on nightly (section 6, I2).
- **Statically linked trimmed LLVM (2.1c):** it shrinks the problem instead of removing it; the compile server already removes it.
- **Higher thresholds as the memory fix (2.1e):** hot loops cross any threshold within milliseconds.
- **Pointer compression:** incompatible with the 64-bit VALUE C ABI.
- **Compact 8-byte header:** `RBasic.klass` is part of the C API.
- **Ropes as the default string representation, and packed int/double array strategies:** C extensions need flat `RSTRING_PTR`/`RARRAY_PTR`. TruffleRuby's gains (ropes 0.9-9.4x) come with a non-C ABI.
- **Meta-tracing, trace JITs (PyPy, LuaJIT) and Truffle partial evaluation:** each would rebuild the tiers. The JVM-based Rubies use one to two orders of magnitude more memory than CRuby/YJIT (https://railsatscale.com/2023-11-07-yjit-is-the-most-memory-efficient-ruby-jit/), the opposite of the lead's goal.
- **Full lazy basic-block versioning:** ZJIT's authors moved to a method SSA JIT. YJIT keeps all contexts, which costs memory (ZJIT production post).
- **Sea of nodes for a mid-tier:** V8 left it, because a CFG compiled twice as fast.
- **SATB or the Go hybrid barrier:** both need the old value at every store, which the C extension memcpy path cannot provide (collect.rs:30).
- **Heap snapshots now:** C-extension state.
- **JRuby invokedynamic:** the JRuby wiki only says that indy trades warm-up for peak (https://github.com/jruby/jruby/wiki/PerformanceTuning). There is nothing transferable to a non-JVM runtime.

## 11. Sources

### Read in this pass (VERIFIED)

**Ruby: docs and engineering posts**
- https://raw.githubusercontent.com/ruby/ruby/master/doc/jit/yjit.md
- https://raw.githubusercontent.com/ruby/ruby/master/doc/jit/zjit.md
- https://railsatscale.com/2025-05-14-merge-zjit/
- https://railsatscale.com/2025-12-24-launch-zjit/
- https://railsatscale.com/2026-03-18-how-zjit-removes-redundant-object-loads-and-stores/
- https://railsatscale.com/2026-05-27-a-new-register-allocator-for-zjit/
- https://railsatscale.com/2026-07-28-the-inliner-is-yielding-benefits/
- https://railsatscale.com/2026-09-01-zjit-gc-fastpath/
- https://railsatscale.com/2026-10-09-zjit-is-now-as-fast-as-yjit/
- https://railsatscale.com/2026-10-21-rails-is-a-jit-compiler/
- https://railsatscale.com/2026-11-09-metaprogramming-on-a-budget/
- https://railsatscale.com/2025-01-10-yjit-3-4-even-faster-and-more-memory-efficient/
- https://railsatscale.com/2023-12-04-ruby-3-3-s-yjit-faster-while-using-less-memory/
- https://railsatscale.com/2023-11-07-yjit-is-the-most-memory-efficient-ruby-jit/
- https://railsatscale.com/2023-09-18-ruby-3-3-s-yjit-runs-shopify-s-production-code-15-faster/
- https://railsatscale.com/2023-08-29-ruby-outperforms-c/
- https://railsatscale.com/2025-05-21-fast-allocations-in-ruby-3-5/
- https://railsatscale.com/2025-06-03-implementing-embedded-typeddata-objects/
- https://railsatscale.com/2025-09-16-reworking-memory-management-in-cruby/
- https://railsatscale.com/2023-01-12-how-to-load-code-efficiently-in-ruby/
- https://shopify.engineering/ruby-variable-width-allocation
- https://pointersgonewild.com/2021/06/02/yjit-building-a-new-jit-compiler-inside-cruby/

**Ruby: source, under https://raw.githubusercontent.com/ruby/ruby/master/**
- yjit/src/: core.rs, invariants.rs, options.rs, stats.rs, backend/ir.rs, codegen.rs (0-400k characters)
- zjit/src/: profile.rs, options.rs
- vm_core.h, vm_callinfo.h, shape.h, include/ruby/internal/core/rstring.h, internal/hash.h, hash.c, string.c
- gc/default/default.c, insns.def, compile.c, array.rb, numeric.rb

**Ruby: paper abstracts**
- https://api.semanticscholar.org/graph/v1/paper/DOI:10.1145/3486606.3486781
- https://api.semanticscholar.org/graph/v1/paper/DOI:10.1145/3617651.3622982

**Bootsnap**
- https://raw.githubusercontent.com/Shopify/bootsnap/main/README.md

**V8**
- https://v8.dev/blog/sparkplug
- https://v8.dev/blog/maglev
- https://v8.dev/blog/leaving-the-sea-of-nodes
- https://v8.dev/blog/v8-lite
- https://v8.dev/blog/code-caching-for-devs
- https://v8.dev/blog/preparser
- https://v8.dev/blog/concurrent-marking
- https://v8.dev/blog/trash-talk
- https://v8.dev/blog/pointer-compression
- https://v8.dev/blog/liftoff
- https://raw.githubusercontent.com/v8/v8/main/src/heap/heap-controller.cc

**JavaScriptCore and SpiderMonkey**
- https://webkit.org/blog/10308/speculation-in-javascriptcore/
- https://webkit.org/blog/5852/introducing-the-b3-jit-compiler/
- https://webkit.org/blog/7122/introducing-riptide-webkits-retreating-wavefront-concurrent-garbage-collector/
- https://hacks.mozilla.org/2019/08/the-baseline-interpreter-a-faster-js-interpreter-in-firefox-70/
- https://hacks.mozilla.org/2020/11/warp-improved-js-performance-in-firefox-83/

**CPython and PyPy**
- https://peps.python.org/pep-0659/
- https://peps.python.org/pep-0744/
- https://docs.python.org/3.14/whatsnew/3.14.html
- https://mail.python.org/pipermail/python-dev/2012-December/123028.html
- https://pypy.org/posts/2010/11/efficiently-implementing-python-objects-3838329944323946932.html

**Interpreters, copy-and-patch, LuaJIT, Rust**
- https://blog.reverberate.org/2021/04/21/musttail-efficient-interpreters.html
- https://github.com/rust-lang/rust/issues/112788
- https://arxiv.org/abs/2011.13127 (copy-and-patch)
- https://arxiv.org/abs/2411.11469 (Deegen abstract)
- https://sillycross.github.io/2022/11/22/2022-11-22/
- https://sillycross.github.io/2023/05/12/2023-05-12/
- https://raw.githubusercontent.com/LuaJIT/LuaJIT/v2.1/src/lj_opt_sink.c
- https://raw.githubusercontent.com/LuaJIT/LuaJIT/v2.1/src/lj_snap.c

**Cranelift and LLVM**
- https://cranelift.dev/
- https://raw.githubusercontent.com/bytecodealliance/wasmtime/main/cranelift/README.md
- https://blog.rust-lang.org/inside-rust/2020/11/15/Using-rustc_codegen_cranelift/
- https://llvm.org/docs/ORCv2.html
- https://llvm.org/docs/JITLink.html
- https://llvm.org/docs/CMake.html
- https://llvm.org/docs/LangRef.html (partial)
- https://llvm.org/docs/BranchWeightMetadata.html
- https://maskray.me/blog/2021-05-16-elf-interposition-and-bsymbolic

**GC papers (read via local PDF text extraction)**
- https://arxiv.org/abs/2204.10455 (MemBalancer; PDF)
- https://ssw.jku.at/Research/Papers/Stadler14/Stadler2014-CGO-PEA.pdf
- https://www.steveblackburn.org/pubs/papers/lxr-pldi-2022.pdf
- https://www.steveblackburn.org/pubs/papers/immix-pldi-2008.pdf
- https://www.steveblackburn.org/pubs/papers/consrc-oopsla-2014.pdf

**Go and MMTk**
- https://go.dev/doc/gc-guide
- https://go.googlesource.com/proposal/+/master/design/44167-gc-pacer-redesign.md
- https://go.googlesource.com/proposal/+/master/design/17503-eliminate-rescan.md
- https://raw.githubusercontent.com/mmtk/mmtk-core/master/src/plan/concurrent/mod.rs

**JVM, .NET, Android, HHVM, Julia, Dart, TruffleRuby, JRuby**
- https://raw.githubusercontent.com/openjdk/jdk/master/src/hotspot/share/oops/markWord.hpp
- https://eclipse.dev/openj9/docs/jitserver/
- https://www.usenix.org/conference/atc22/presentation/khrabrov
- https://eclipse.dev/openj9/docs/aot/
- https://docs.azul.com/prime/analyzing-tuning-warmup (no numbers)
- https://devblogs.microsoft.com/dotnet/performance-improvements-in-net-8/
- https://source.android.com/docs/core/runtime/jit-compiler
- https://research.facebook.com/publications/hhvm-jump-start-boosting-both-warmup-and-steady-state-performance-at-scale/
- https://julialang.org/blog/2023/04/julia-1.9-highlights/
- https://mrale.ph/dartvm/
- https://chrisseaton.com/truffleruby/small-data-structures/
- https://chrisseaton.com/truffleruby/ropes-manlang.pdf
- https://github.com/jruby/jruby/wiki/PerformanceTuning

**mimalloc**
- https://microsoft.github.io/mimalloc/group__options.html

### Failed, and what I tried instead (claims depending on these are UNVERIFIED)

- **YJIT papers.** ACM DL returned 403 (VMIL 2021 at 10.1145/3486606.3486781, MPLR 2023 at 10.1145/3617651.3622982). I tried web.archive.org (the tool cannot fetch it), the arXiv API (not posted there), the author's GitHub and blog, and Google Scholar (captcha). I fell back to the Semantic Scholar abstracts. Body numbers are UNVERIFIED.
- **JEP 450/519 savings numbers.** openjdk.org returned 403, as did wiki.openjdk.org (Lilliput). The header layout was read from markWord.hpp instead.
- **LuaJIT allocation-sinking wiki** (wiki.luajit.org): TLS certificate error. I read the LuaJIT source instead. The benchmark numbers from that wiki are UNVERIFIED.
- **HHVM OOPSLA 2014 and PLDI 2018.** Semantic Scholar returned 429 and arXiv has nothing. Only the Jump-Start abstract numbers were read.
- **Winch** (bytecodealliance.org article): 404.
- **Azul Cloud Native Compiler page**: 404. The docs page has no numbers.
- **YJIT 3.4 post at the first URL tried**: 404. The correct URL (2025-01-10) was read.
- **Not found at all:** the size of a statically linked, trimmed, X86-only LLVM; Cranelift's library and RSS size; Liftoff absolute compile speeds (charts only); MemBalancer body tables beyond the abstract and formula; CRuby `sizeof(RHash)`; TruffleRuby memory footprint numbers.
- **Not covered in depth:** Shenandoah and ZGC (only via the LXR comparison table); JRuby indy internals; PyPy storage strategies paper (only the maps post).
