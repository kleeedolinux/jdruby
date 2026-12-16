# Annotations (v0)

Optional annotations written in **valid Ruby**, so one file runs on CRuby and
on JDRuby. On JDRuby they are checked and give the compiler facts and
hints; on CRuby the shim gem `shim/jdruby-annotations` turns every one of
them into a no-op (`#:` signatures are comments and need nothing).

```ruby
require "jdruby/annotations"      # JDRuby: lib/jdruby/annotations.rb
                                  # CRuby: the shim (gem or -I shim/jdruby-annotations/lib)
class Vec
  extend JDRuby::Annotations

  #: (Integer, Integer) -> Integer
  final def dot(a, b) = a * b     # cannot be redefined or overridden
  never_inline def slow(x) = x
  sealed!                         # last statement: the class is closed
end
```

There are two classes of annotation.

## 1. Hints: erased, never change behaviour

Ignoring a hint is always correct; nothing checks them.

| hint | JDRuby v0 does | interpreter / baseline | LLVM tier |
|---|---|---|---|
| `inline def` | HIR inliner accepts the callee up to 4x the size limit (`jdruby-opt` inline.rs `inlinable_y_impl`) | nothing | via the HIR inliner |
| `never_inline def` | HIR inliner never inlines it | nothing | via the HIR inliner (no `noinline` attribute yet) |
| `hot def` | promoted to LLVM on its 2nd call (call counter starts at threshold - 2, jdruby-interp `load`) | promotion policy | compiled early |
| `cold def` | never promoted by its call count (loops in it still OSR) | promotion policy | none |
| `aot def` | recorded (`HINT_AOT`); `jdruby build --release` compiles whole files ahead of time anyway | nothing | nothing |

They are recognised syntactically: a call without receiver named as above
whose single argument is a `def` (nestable: `final hot def f`). At run time
they return the method name, like `private def`.

Designed, not implemented: `likely`/`unlikely` on a branch (LLVM
`!prof branch_weights`), `unroll`/`vectorize` on a loop (`llvm.loop`
metadata), LLVM `alwaysinline`/`noinline`/`hot`/`cold` function attributes
and section placement.

## 2. Promises: facts the optimiser may rely on

### Checked (v0): violations raise at the point of violation

* **`final def m` / `final :m, ...`** — redefining `m` in its class raises
  `FrozenError` ("can't redefine final method A#m") and the final method is
  put back; defining `m` in a subclass raises `FrozenError` ("can't override
  final method A#m in B") and the override is removed. Implemented by
  `method_added` in lib/jdruby/annotations.rb. Not covered: `alias_method`
  onto a final name in a subclass is treated as an override; `define_method`
  is covered (it fires `method_added`); a final method of a *module* is not
  checked.
* **`sealed!`** (last statement of the class body) — afterwards defining,
  aliasing (`method_added`), `remove_method`, `undef_method`/`undef`,
  `include`, `prepend` on the class raise `JDRuby::SealedError` (a
  `TypeError`; a redefinition is undone), and subclassing it from another
  file raises in `inherited` (the file is `caller_locations` of `sealed!`).
  Reopening the class without changing it is allowed. Constants are not
  covered.
* **Typed signatures** — RBS inline method types in a `#:` comment on the
  line(s) directly above the `def` (or `final def`, ...). Only files that
  opt in with the magic comment `# jdruby: typed` (among the leading comment
  lines) are checked (cg26, main 25070): elsewhere `#:` lines stay comments,
  as on CRuby, because gems ship RBS their own code violates (zeitwerk 2.8.3
  passes nil and Pathname where its signatures say String).
  `JDRUBY_SIG_ALL=1` checks every file. A union parameter type
  (`String | Pathname`) is unchecked. Supported subset:
  positional (required and optional) parameters of type `Integer`, `Float`,
  `String`, `Array`, `nil`/`NilClass`, `T?` (or nil), `?T` (optional
  parameter marker), `untyped`/anything else = unchecked; a parameter name
  after the type is allowed. The lowering (`jdruby-lower` lower.rs
  `sig_checks`) emits at method entry, for each typed parameter, the HIR
  instruction `IsType` (cg20: a tag test for Integer/Float/nil, plus the
  heap kind byte for Bignum/Float/String/Array; subclasses pass, `T.===` is
  not called; interpreter, baseline JIT and LLVM; in a typed LLVM version a
  register already known to be a Fixnum/raw Float needs no test) (and
  `IsNil` for `T?`) and otherwise, on a cold path that never rejoins the
  body, `raise TypeError, "m: parameter x must be Integer (got String)"`. The
  return type is parsed and **not** checked. Overloads (`#:` on several
  lines, or `| (` in the type) give no checks. Rest, keyword and block
  parameters end the checked list. A comment line between the `#:` line and
  the `def` drops the signature.

Why RBS inline and not a `sig` DSL: `#:` comments cost nothing on CRuby (no
gem, no block evaluated per method definition, unlike Sorbet's
`sig { params(...).returns(...) }`, which needs `sorbet-runtime`), RBS ships
with Ruby, and Steep/RBS read the same comments (rbs `docs/inline.md`: `#:`
and `# @rbs` method types).

What the compiler does with them (v0): declared `Integer`/`Float`
parameters seed the speculation hints of `jdruby_opt::types::analyze`
(typed block versions start from them); the inliner does not count the
raising block against the callee size, so typed methods inline like plain
ones, and a check whose argument is a literal of the declared type at the
call site is removed after inlining (`jdruby_opt::fold_type_checks`; this
also keeps typed constructors inlinable for scalar replacement).
cg21: a method with a checked non-nilable `Integer`/`Float` parameter gets
typed block versions of its whole body even without a loop
(`jdruby_opt::types::analyze`; `JDRUBY_ANNOT_SPEC=0` turns it off): Float
arithmetic stays in raw doubles and boxes once at the return, so the checked
signature pays for itself. The raising side of a check is cold everywhere:
scalar replacement treats it as a deopt exit (`jdruby-opt` sroa.rs; before,
the fail path's `self.raise` kept an inlined receiver allocated, the 44%
AOT `sealed` loss), the LLVM emitter marks the branch unlikely, emits the
fail block compact or, with deopt, as a stub that finishes in the
interpreter (`emit.rs` `cold_blocks`), and the baseline JIT tests the tag and
kind byte inline (`jdruby-interp` baseline.rs `Op::IsType`). An `Integer`
check does not prove a Fixnum (Bignums pass), so the typed versions still
test the tag, and a passed check is not fed forward as a Fixnum fact.
`final`/`sealed!` are recorded
(`jdruby_ir::Annot`, `HINT_FINAL`) but **not** yet used by the optimiser
(design below). `value_class` is not in v0.

The violation errors above are raised by the hooks in
lib/jdruby/annotations.rb on JDRuby. On CRuby the shim
(shim/jdruby-annotations) defines the same methods as no-ops, so nothing
raises there: a program that relies on the error is not portable, and that
is the promise: a program that runs correctly on JDRuby never violates it,
so it runs identically on CRuby.

### Permanent assumptions from `final` / `sealed!` (design, cg22; not built)

Goal: a call `r.m` where `r` is proven to be an instance of `C` (self of a
method of `C`, a parameter checked by a `#:` class type, an inlined `C.new`)
and `m` is `final` in `C` or `C` is sealed with `m` defined in this file
compiles to a direct call / inlined body with no class check and no
per-name invalidation registration. What blocks it today (measured on the
tree, not guessed):

1. `#:` signatures have no user-class types (`jdruby_ir::DeclTy` is
   Integer/Float/String/Array/Nil): `#: (Vec2) -> Integer` emits no check,
   so a parameter is never proven to be a `Vec2`. Needed: `DeclTy::Class`
   (constant path, resolved once per site) and `IsType` on it in the three
   tiers.
2. The checks run after the definition is installed (`method_added`), and
   these violations are not seen at all: a singleton method or `extend` on
   an instance of a sealed class / final owner, `include` of a module into
   a subclass of a final owner, `prepend` into a non-sealed final owner,
   refinements of `C`, `instance_method(:remove_method).bind_call(C, ...)`.
   A guard-free call site is only sound if the runtime refuses these before
   installing: a hook `assume::check_perm(th, class, name) -> R<()>` called
   by class.rs `add_method` / include / prepend / extend / refine (runtime
   owner's API change), with the fact table (owner class, name) and sealed
   classes kept in assume.rs.
3. Where it would pay: in bench/annot the receivers are already exact.
   `sealed`'s `a`/`b` are scalar-replaced (one cached class compare per
   inlined call) and `poly`'s site has two definitions of `area`, so the
   inliner does not inline it: neither has a guard that `final`/`sealed!`
   could remove. The measurable win would be a sealed hierarchy with one
   definition of `m` reached from many receiver classes (no per-class cache
   miss) and code compiled while unrelated classes keep defining the same
   name (no per-name invalidation). Decide with a benchmark of that shape
   before building it.

Interim alternative (sound without 2): sites that use a permanent fact
register the unit's invalid word once under a single "permanent" key that
assume.rs sets on any violation it sees in `method_added` /
`hier_changed`, so no per-site guard, one registration per unit.

### Unchecked promises: designed, not implemented

Explicit opt-in under a visibly unsafe spelling (`JDRuby.assume(...)` /
`unchecked pure def`), erased and trusted in release builds, verified
dynamically under `JDRUBY_CHECK_ANNOT=1` (planned default in the interpreter
tier and `jdruby test`): `pure` (no side effects -> CSE, hoisting, dead-call
elimination; LLVM `memory(none)`/`readonly`-like), `noescape` on a block or
argument (no env/heap capture -> stack allocation), `no_overflow` /
`wrapping` integer arithmetic (`nsw` / plain i64 instead of overflow check +
Bignum), `nonnil`, `frozen`/`immutable` arguments (`noalias`/`readonly`
facts), `no_raise` (`nounwind`-like: no UNDEF check after the call).

## Cost today (measured)

cg20, `tools/cg20_annot_bench.sh` (bench/annot/*_plain.rb vs *_annot.rb, same
code; best of 5, wall s; box load 9-12; AOT = `jdruby build --release`;
YJIT = CRuby 4.0.9 --yjit with shim/jdruby-annotations):

| benchmark | JIT plain | JIT annot | AOT plain | AOT annot | YJIT plain | YJIT annot |
|---|---|---|---|---|---|---|
| arith (typed Integer/Float kernel) | 0.339 | 0.379 | 0.361 | 0.385 | 0.915 | 0.932 |
| sealed (final methods, sealed class) | 0.291 | 0.302 | 0.143 | 0.206 | 0.812 | 0.814 |
| point (typed Float constructor) | 0.254 | 0.283 | 0.226 | 0.235 | 0.525 | 0.528 |

cg21, same script and settings (box load 8-11), after the changes above:

| benchmark | JIT plain | JIT annot | AOT plain | AOT annot | YJIT plain | YJIT annot |
|---|---|---|---|---|---|---|
| arith | 0.357 | 0.307 | 0.377 | 0.271 | 0.960 | 0.957 |
| sealed | 0.305 | 0.300 | 0.151 | 0.146 | 0.859 | 0.837 |
| point | 0.258 | 0.199 | 0.231 | 0.132 | 0.537 | 0.536 |
| float (Horner kernel, 4 Float params) | 0.236 | 0.167 | 0.224 | 0.102 | 0.653 | 0.653 |
| poly (2 classes at one call site) | 0.135 | 0.140 | 0.068 | 0.071 | 0.410 | 0.431 |

cg22, `poly` and `sealed` only, 3 interleaved rounds of best of 5 (load
6-17): poly JIT plain 0.131/0.132/0.135 vs annot 0.137/0.138/0.139, AOT
0.068/0.069/0.068 vs 0.070/0.070/0.070, YJIT 0.407/0.401/0.413 vs
0.412/0.411/0.417; sealed ties (JIT 0.287-0.294 vs 0.288-0.297, AOT 0.142-0.143
vs 0.143-0.149, one 0.273 outlier). So poly's loss is real but small: +4% JIT,
+2-3% AOT, in every round. It is not load time (`require "jdruby/annotations"`
costs nothing measurable: `-e 1` 0.005 s with or without it); the call site
is not inlined (two definitions of `area`), so each call pays the `#:` entry
check of `k`. Not fixed this round.

Annotated code is now faster where a typed body does arithmetic (AOT up to
2.2x, JIT up to 1.4x) and ties elsewhere; `poly` is 3-4% slower (one run of
5; within this box's noise but not shown to be noise). The rest of this
section is cg20's state, kept for the record.

So annotations are still a correctness tool, not a speed-up: with the
`IsType` check (cg19's send-based check cost 2.1x) annotated code is 4-12%
slower in the JIT and up to 44% slower in AOT (sealed: the check on a
non-literal argument of an inlined typed method; not yet explained), never
faster. Not done yet: using the proven type after the check (unboxed
Integer/Float parameters without a speculation guard) and guard-free calls
from `final`/`sealed!` (permanent assumptions in assume.rs).
