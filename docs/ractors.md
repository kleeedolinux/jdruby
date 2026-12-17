# Ractors in JDRuby

Status (compat7, 2026-12-16, decision in team chat 25822): Ractors are **concurrent, not
parallel**.

`Ractor.new` runs its block in a green Thread (the same scheduler as `Thread`), so a program
that uses Ractors runs and gets CRuby's results, but never uses more than one CPU core for
Ruby code. True parallel Ractors need per-Ractor heaps or locking in the GC and the runtime.
That is a later item owned by the GC lead.

Implemented (`lib/jdruby/ractor.rb`, Ruby 4.0 API):

- `Ractor.new(*args, name:)`, `#value`, `#join`, `#name`, `#inspect`, `#close`, `#monitor` / `#unmonitor`
- `Ractor::Port` (`send`, `<<`, `receive`, `close`, `closed?`); `Ractor#send` / `<<`, `Ractor.receive`
- `Ractor.select`, `Ractor.current`, `Ractor.main`, `Ractor.main?`, `Ractor.count`
- ractor-local storage (`Ractor[]`, `Ractor#[]`, `Ractor.store_if_absent`)
- `Ractor.make_shareable`, `Ractor.shareable?`, `Ractor.shareable_proc`, `Ractor.shareable_lambda`
- `Ractor::RemoteError` (with `#cause` and `#ractor`); the failing Ractor reports on STDERR, as in CRuby
- arguments and messages are deep-copied unless they are shareable
- `send(obj, move: true)` (Port and Ractor): the receiver gets the copy and the sender's object
  becomes a `Ractor::MovedObject` (every method raises `Ractor::MovedError`; compat8,
  `ObjectSpace.__jd_move` in kernel.rs; only the top-level object is marked)

Not enforced yet (CRuby raises; JDRuby runs the code):

- block isolation (`can not isolate a Proc because it accesses outer variables`)
- access checks from non-main Ractors: global variables, class variables, constants holding
  unshareable objects, instance variables of shareable objects

Test: `tests/stdlib/compat7_ractor.rb` (output identical to CRuby 4.0.9). For CRuby's
`bootstraptest/test_ractor.rb` run through `tools/compat7_btest.rb`, CRuby passes 116 of 154
and JDRuby 70 of 154. Before this change JDRuby passed about 0, because `Ractor.new` raised.
compat8 (final ~/compat8w/bin6, `tools/compat8_final.sh`): CRuby 115 of 154, JDRuby 72 of 154.

compat11: access checks from non-main Ractors, now enforced:

- class variables holding unshareable values (read): `can not access class variables from
  non-main Ractors (@@cv from C)`
- constants holding unshareable values (read, also through a method called from the Ractor),
  and constant assignment with an unshareable value from a non-main Ractor
- How: once a Ractor exists (`RACTOR_SEEN`), runtime `entry.rs` (`jd_rt_const_get`,
  `_from`, `_top`, `jd_rt_const_set`, `jd_rt_cvar_get`) calls `vm.rs` `ractor_iso_check`,
  which asks `Ractor.__jd_iso_check` (lib/jdruby/ractor.rb) for heap values that are not
  modules or frozen plain Strings. Constant caches are not filled from then on (the first
  Ractor bumps `const_serial` once). Frames of require/load are exempt (CRuby runs them as
  the main Ractor), and so are STDIN/STDOUT/STDERR/ENV/ARGF.
- Also: `Ractor::Error < RuntimeError`, `IsolationError < Error`; `make_shareable` checks a
  Proc's self and a Method's receiver; `Ractor#[]` from another Ractor raises; `value` moves
  (same object) and only one successor Ractor may take it; `monitor` of a terminated Ractor
  is false; a non-main Ractor sees only shareable objects in `ObjectSpace.each_object`;
  `trap` from a non-main Ractor needs an isolated block.
- Still not enforced: instance variables of shareable objects and of classes/modules,
  `define_method` with an unshareable Proc, `shareable_proc` self (nil in CRuby).

bootstraptest/test_ractor.rb with `tools/compat7_btest.rb`: JDRuby 99 of 154 (compat10: 77),
CRuby 115. Test: `tests/stdlib/compat11_ractor_iso.rb`.
