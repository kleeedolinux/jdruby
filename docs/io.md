# IO lifetime in JDRuby

Use block forms such as `File.open(path) { |file| ... }` or call `close`
in an `ensure` clause when timing matters. This is particularly important
for connection pools, temporary files, pipes, and subprocesses. Explicit
close can report errors while flushing, and closing an `IO.popen` stream
also waits for its child. Use `fsync` separately when durability matters.

## Descriptor ownership

On Linux, JDRuby tracks descriptors it creates for Ruby IO objects.
The implementation lives in `crates/jdruby-core/src/io/ownership.rs`.

| Source | Behavior when the Ruby object becomes unreachable |
| --- | --- |
| Files opened by path, `IO.dup`, `IO.pipe`, `IO.popen` | Reclaim owned descriptors, including separate read and write ends |
| Sockets opened or accepted by the Ruby socket library, socket pairs, `UNIXSocket#recv_io` returning an IO | Reclaim the socket or the received descriptor |
| `IO.sysopen`, `sysaccept`, `recv_io(nil)`, descriptors supplied by native code | Leave the raw descriptor with the caller |
| `IO.new(fd)` or `IO.for_fd(fd)` on an externally supplied descriptor | Explicit `close` closes it by default. Garbage collection leaves it with the caller |
| `autoclose = false` or descriptors 0, 1 and 2 | Leave the underlying descriptor open |

The raw descriptor cases differ from CRuby when an application expects an
arbitrary wrapper to close a descriptor during garbage collection. Give
each descriptor a single owner. When a library borrows a descriptor, use
`autoclose: false` and keep its owning object alive while using the wrapper.

## Standard streams and Ractors

Each Ractor starts with its own IO wrappers for file descriptors 0, 1
and 2. Its threads and Fibers see the same assignments to `$stdin`,
`$stdout` (also `$>`) and `$stderr`. Redirecting these globals by assignment
affects only the current Ractor. The `STDIN`, `STDOUT` and `STDERR` constants
refer to the main Ractor's objects. Reading them from another Ractor raises
`Ractor::IsolationError`.

The wrappers share the underlying process descriptors. Closing a wrapper
leaves its standard descriptor open. Calling `reopen` or changing file
status flags can affect other Ractors using the same descriptor. For
independent output capture, assign a local `StringIO` to `$stdout`.

## What garbage collection does

Ownership records are allocated when descriptors are acquired. An IO may
be swept while the heap lock is held on another thread. Its destructor
publishes the existing write buffer and the close decision into a
preallocated record. It runs no Ruby code, takes no registry lock, and
performs no IO. The VM thread drains completed records outside the
collector, with Ruby execution serialized. Drain points include explicit
`GC.start`, `GC.compact`, the C API's GC entry points while holding the
GVL, acquisition of new descriptors, and shutdown.

An automatic collection may leave a completed record pending until the
next drain. Conservative stack scanning can also keep an otherwise
unreferenced object alive for additional collections. GC alone provides
no deadline for releasing resources.

A Ruby close or descriptor replacement invalidates the previous ownership
record. A later completion for that generation cannot close a newly
opened file, even when the descriptor number and path are reused. The
drain checks device, inode, and file type again before using the fd.
Native code can bypass these checks by closing and reopening the same file
or replacing an fd concurrently with the drain. Coordinate descriptor
lifetime with the VM before making such changes in an extension.

For a managed socket, an `OpenSSL::SSL::SSLSocket` keeps the original
descriptor identity across waits. Reopening the underlying IO detaches
the TLS connection. A pending operation then raises an IO error and
closing the old TLS connection leaves the replacement alone, even with
`sync_close` enabled. Create a new TLS connection for the new socket.

## Limits of deferred cleanup

- Buffered output is best effort. The drain attempts regular file writes
  and nonblocking writes to pipes and sockets. It can discard output on
  errors, backpressure, or unsupported devices. Use explicit flush and
  close to observe write failures.
- A slow filesystem or a socket with `SO_LINGER` enabled can delay the VM
  during a drain. This happens outside the collector. The drain never
  calls a Fiber scheduler or waits for a pipe or socket to become writable.
- Reclaiming `IO.popen` descriptors does not reap the child. Close the
  stream explicitly or use `Process.wait` to avoid leaving a zombie.
- Ownership checks rely on the VM thread serializing Ruby descriptor
  operations. Native workers without the GVL leave pending records for
  the VM thread.

## Verification

Run `tests/stdlib/compat13_io_gc.rb` under JDRuby and the reference Ruby
on Linux with `/proc/self/fd` mounted. The test counts real descriptors
after repeated full collections. It covers files, duplicates, reopened
files, pipes, socket pairs, TCP connections and descriptor transfer. It
also checks the survival of externally owned and replacement descriptors
and validates the buffered contents of every file actually reclaimed.
The count permits a few conservative stack references.

The neighboring `compat13_io_ractor.rb` exercises standard stream isolation
across threads, Fibers and nested Ractors. The `compat13_io.rb`, `compat13_io_buffers.rb`,
`compat13_io_socket.rb`, and `compat13_io_process.rb` tests exercise
explicit close, descriptor reuse during a wait, nonblocking IO, transfers,
and process redirection. The `tests/openssl/compat13_io_tls.rb` test
exercises a handshake against a full local socket. To check descriptor
reuse and aliases, run the core crate tests `tls_reopen_detaches_the_old_handle`
and `io_alias_cannot_close_a_replacement_descriptor`.
