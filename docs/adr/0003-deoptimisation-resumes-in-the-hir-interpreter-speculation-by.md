# ADR-0003: Deoptimisation resumes in the HIR interpreter; speculation by registered assumptions

- status: accepted
- date: 2026-12-15
- affects: crates/jdruby-codegen,crates/jdruby-opt,crates/jdruby-interp,crates/jdruby-runtime
- supersedes: -

## Context
Every compiled fast path is still guarded per operation (redefinition flags, method serial, class checks). Measured on fib(32): removing all redefinition checks is worth 2.4 ms of 31 ms, and a sound scheme with a re-check after each call return gains nothing. Without a way to leave compiled code at an arbitrary point, class monomorphisation, deeper inlining and region allocation cannot be made safe either.

## Decision
Compiled code may deoptimise at defined points (after calls, at polls/back-edges, at failed guards) by materialising the HIR register array, env and frame for (function, block, instruction) and resuming in the tier-0 interpreter, which executes the same HIR. Speculations are registered as assumptions with the runtime (builtin operator definitions, resolved method entries, attr slots, class hierarchy facts, constant values); a redefinition invalidates dependent code, which deopts at its next deopt point; fast paths drop their per-operation checks.

## Alternatives considered
Return-address patching (per-arch, fragile with LLVM-generated frames); keep per-operation guards (ceiling reached); side exits to a generic compiled copy as today (doubles code size, cannot cover inlined frames with scalar-replaced state in general).

## Consequences
Compiled code needs deopt metadata per deopt point (register locations incl. unboxed and scalar-replaced values, virtual inlined frames). Interpreter and compiler must agree on HIR state exactly; tier-agreement tests gain forced-deopt modes.
