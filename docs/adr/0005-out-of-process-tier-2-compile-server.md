# ADR (proposed, cg25): the LLVM tier compiles in an out-of-process compile server

Status: proposed (written by cg25 from the code as it is; implemented by mem1/cg2x,
default on). To be accepted by the CTO.

## Context

* Tier 2 (ADR-0002) compiles hot HIR units with LLVM. In-process, that maps libLLVM
  (~47 MB RSS measured by obj2/mem1, `JDMEM llvm=`), runs LLVM's allocator and static
  state inside the Ruby process, and makes `exit` unsafe while a compile is running
  (static destructors under the compiling thread, `jdruby_interp::quiesce`).
* Memory is the weak number against CRuby (scoreboard), and most processes (scripts,
  `rails runner`, tests) compile little or nothing.

## Decision

1. `jdruby --compile-server` (crates/jdruby-codegen/src/oop_server.rs) is the same
   binary started on demand (`/proc/self/exe`, socketpair on stdin/stdout). The parent
   sends the module TEXT (LLVM IR emitted by emit.rs) + options; the server parses,
   optimises and generates a relocatable x86-64 ELF object (static relocation model,
   large code model) and returns it. The parent links it with its own small linker
   (oop_link.rs: sections mapped RX/RW, R_X86_64_64/PC32/PLT32/GOTPCREL resolved
   against the runtime ABI table and the process symbols). libLLVM is never loaded
   in the Ruby process (`llvm_loaded=false`).
2. Failure policy: server unreachable or crashed -> the compile fails and the function
   stays in the interpreter/baseline tier (never an abort, never LLVM in-process).
   `JDRUBY_JIT_SERVER_FALLBACK=1` compiles in-process (debugging only).
   `JDRUBY_JIT_SERVER=0`: in-process MCJIT as before. The server exits on EOF or after
   `JDRUBY_JIT_SERVER_IDLE` seconds.
3. Persistent object cache (`~/.cache/jdruby-jit`, `JDRUBY_JIT_CACHE=0`): objects keyed
   by a 128-bit hash of module text + options + binary identity + CPU. A warm run
   installs tier-2 code without starting the server. The module text must therefore be
   free of addresses of this process: cg25 replaced the absolute parent-meta addresses
   of lazily compiled modules by external symbols `@<pre>xm<k>` resolved at link time
   (emit.rs `subst_metas` / `ext_meta_addr`; `JDRUBY_JIT_ABS_META=1` = old form).
   Before that, every warm Rails boot re-sent its 11 compiles to the server.

## Consequences

* RSS of non-compiling processes has no LLVM; compiling processes pay one extra
  process (its RSS is not in the parent's) and a socket round trip per module.
* Anything the emitter puts into the text that varies per run (addresses, counters,
  hash-map iteration order) silently disables the cache: check with `JDRUBY_RAW_IR=dir`
  over two runs (diff of the .ll files must be empty).
* Open: compile-server reachability inside sandboxes that forbid fork/exec (the
  TIER=2 loader then has nothing to run: see the open LoadError report).
