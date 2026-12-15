# ADR-0001: JDRuby architecture: Rust crates, Prism front end, register IR, LLVM back end, UNDEF-sentinel exceptions, conservative-root mark-region JDGC

- status: accepted
- date: 2026-12-14
- affects: crates/jdruby-abi,crates/jdruby-ir
- supersedes: -

## Context
Lead wants a Ruby 4.0-compatible implementation that runs gems/Rails, is faster than every Ruby, does less GC, is native via LLVM, modular Rust crates.

## Decision
Workspace crates: abi (Value tagging identical to CRuby, Header, Frame, JdFn, RT_FNS table), gc (JDGC), syntax (Prism), ir, lower, opt, codegen (LLVM 18 JIT+AOT), runtime, core, native, capi, jdruby (CLI). Exceptions and non-local exits are an UNDEF return sentinel checked after calls, not unwinding. GC roots are conservative on stacks (objects referenced from stacks never move), precise in the heap; Immix-style mark-region with sticky-mark generations. Captured locals live in heap envs, the rest in registers. Reference oracle: CRuby 4.0.9 at ~/jdruby/ref/bin/ruby on maria-cpu.

## Alternatives considered
Own parser (rejected: Prism is the official parser, guarantees syntax compat). Zero-cost unwinding with landing pads (rejected for now: complex through Rust frames; sentinel is one predictable branch). Precise moving GC with LLVM statepoints (rejected: C extensions and compiled frames hold raw pointers). C++ (lead allowed Rust or C++; Rust chosen for crates/modularity and safety).

## Consequences
C API can be source-compatible with ruby.h. Blocks currently allocate a Proc per call site: needs a stack-block optimisation. Compaction limited to unpinned objects.
