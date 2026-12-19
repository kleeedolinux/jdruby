# Ractors in JDRuby

JDRuby runs each Ractor on a green Ruby thread. The scheduler interleaves
these threads on one VM thread. Ruby execution uses one CPU core and every
Ractor shares a heap. Use separate processes to run untrusted code or to
execute Ruby in parallel.

## Messages and ownership

The public API in `lib/jdruby/ractor.rb` implements construction, joins,
selection and remote exceptions. The runtime in
`crates/jdruby-core/src/conc/ractor.rs` owns the data behind each Ractor and
Port. The garbage collector traces queued messages, monitor registrations,
local storage and the termination result. These fields are separate from
Ruby instance variables. An application can use its own instance variables
on a Ractor without replacing the mailbox or the result.

- A Port accepts sends from any Ractor. Its creator receives or closes it.
  A receiver can drain queued values after close, including `nil` and
  `false`. The next receive raises `Ractor::ClosedError`.
- `Ractor.select` waits on ports and uses a temporary monitor for each
  Ractor. `monitor` reports `:exited` or `:aborted`. It sends the status
  immediately for an already terminated Ractor.
- A successful `join` waits for termination without claiming the result.
  The first Ractor to claim a result with `value` can read it again. A
  different successor gets `Ractor::Error`. A failed join or value raises
  `Ractor::RemoteError` with the original exception in `cause`.
- A Ractor has its own `Thread.main`, `Thread.list` and local storage.
  Its remaining threads unwind their ensure blocks before the main
  thread publishes the result.
- Each Ractor has its own TracePoint callbacks. Suspending a callback
  preserves its execution frame on the same fiber.
- After a fork from the main Ractor, the child retains the calling
  thread. Handles for other Ractors report termination in the child,
  and their default ports are closed.

## Object transfer

`conc.rs` checks shareability without calling a user-defined `frozen?`.
Ractors and ports are shared handles. Mutable objects passed to a Ractor
or sent to a port are copied by following object references. The copy
preserves aliases and cycles within a message, including hash keys and
defaults, ranges, struct fields and instance variables. Ordinary copies
honor `initialize_clone`.

`send(object, move: true)` prepares the destination graph first. On success
the runtime invalidates each transferred source object. Calls on the moved
objects raise `Ractor::MovedError`. Shareable children keep their identity.
Some native payloads and objects with finalizers cannot be moved safely.
The runtime rejects these operations.

`Ractor.make_shareable` traverses the graph after freezing each node.
`copy: true` makes a copy first. A Ractor block cannot capture outer
locals. `shareable_proc` and `shareable_lambda` copy permitted read-only
captures into an isolated environment and use the supplied `self:`.
The compiler records captured names, assignments and use of `yield`.
An `eval` inside the block can use its own locals. An outer variable
cannot be read or assigned through that `eval`. Compiling `eval` can
add an outer variable to the block's captures. It can also mark a
variable as reassigned, even when isolation prevents the write from
running. This affects future attempts to share the block. An existing
shareable Proc keeps the values captured when it was created.
Methods defined from an ordinary block with `define_method` cannot run
in another Ractor.

## Native extensions

`ruby/ractor.h` declares Ractor-local keys for Ruby values and C pointers.
Each Ractor's threads read the same slots. A value lookup distinguishes an
absent key from one set to `nil`. The collector traces values and calls a
pointer's mark function, including when an old slot may contain a new
Ruby reference. When the storage is collected, the free function receives
the last pointer stored for each key. An extension that replaces a pointer
is responsible for the previous allocation.

`rb_ractor_shareable_p`, `rb_ractor_make_shareable` and
`rb_ractor_make_shareable_copy` use the same graph traversal as Ruby.
The `rb_ractor_stdin`, `rb_ractor_stdout` and `rb_ractor_stderr` functions
and their setters access the same streams as Ruby in the current Ractor.
Each Ractor starts with separate wrappers for file descriptors 0, 1 and
2. The descriptors themselves are shared. The process globals
`rb_stdin`, `rb_stdout` and `rb_stderr` follow the main Ractor.
The VM accepts the
`rb_ext_ractor_safe` declaration without enforcing access restrictions
on extension methods.

## Isolation limits

After the first Ractor starts, the runtime checks ordinary globals,
class variables, constants and selected instance variable accesses.
It restricts `ObjectSpace.each_object` and checks handlers registered
through `trap`. Loading code, built-in libraries and special globals
have exceptions to these checks.

This implementation provides partial isolation. Ruby callbacks such as
custom clone hooks, metaprogramming, inherited fiber storage and native
extensions can retain references outside the message API. JDRuby has
no independent Ractor heaps or general enforcement of object ownership
on every VM operation. A C extension must still follow the threading
contract described in [the gem status notes](../tests/gems-status.md#threads-in-native-extensions).

## Tests

The differential tests in `tests/stdlib` compare behavior with CRuby 4.0.9.

- `compat7_ractor.rb`, `compat8_ractor_move.rb`, `compat11_ractor_iso.rb`
  and `compat12_ractor1.rb` cover the public API and isolation checks.
- `compat13_conc_ractor.rb` exercises port ownership, closure, selection,
  nested threads, fiber storage, error propagation and shutdown.
- `compat13_conc_messages.rb` checks cycles, clone hooks, hashes and moves.
- `compat13_conc_isolation.rb` checks captured locals and implicit yield.
- `compat13_conc_encapsulation.rb` checks reflection, garbage collection
  while messages are queued and the one-successor rule.
- `compat13_conc_eval.rb`, `compat13_conc_methods.rb`, `compat13_conc_moved.rb`
  and `compat13_conc_require.rb` exercise isolation and moved references.
- `compat13_conc_trace.rb` and `compat13_conc_fork.rb` check event delivery
  and the lifecycle of Ractor handles after a fork.

`tests/capi/compat13_ractors` checks key isolation, pointer marking,
standard streams, moved object types and the C entry points for
shareability. Run it with `tests/capi/run.sh`.

Older reports used `tools/compat7_btest.rb` on `bootstraptest/test_ractor.rb`.
That helper counted some assertions, including `assert_normal_exit`,
without checking their outcomes. Use CRuby's bootstrap runner for
measurements of that suite.
