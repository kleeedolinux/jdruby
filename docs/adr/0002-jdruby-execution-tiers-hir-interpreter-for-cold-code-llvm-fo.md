# ADR-0002: JDRuby execution tiers: HIR interpreter for cold code, LLVM for hot code

- status: accepted
- date: 2026-12-14
- affects: crates/jdruby-codegen,crates/jdruby-opt,crates/jdruby
- supersedes: -

## Context
Compiling everything with LLVM up front makes startup-heavy programs slow: gem env 12 s at -O0, require socket 7.5 s at -O2, a spec file 6 s, fib.rb is 27 ms compile of 75 ms. Lazy per-method compilation helped (15 s -> 5.9 s on 8.8k lines) but LLVM time per method still dominates cold code. Lead wants tiering and to beat YJIT everywhere.

## Decision
Tier 0 = a direct interpreter over the HIR (register IR) sharing the runtime entry points, frames and call caches with compiled code; functions and loops that get hot (counters) are compiled by the existing LLVM pipeline (inlining, SROA, typed versions) and installed through method entries; AOT build keeps compiling everything. Later: persistent on-disk code cache keyed by source hash.

## Alternatives considered
Parallel per-method LLVM codegen (still pays LLVM for code run once); persistent cache only (first run stays slow); own template baseline JIT (more work than an interpreter, per-arch).

## Consequences
Two execution engines must agree exactly: differential suite and ruby/spec run in both modes (forced interpreter, forced compile). Hot loops in long-running activations need loop-entry promotion.
