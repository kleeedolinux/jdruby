# env: JDRUBY_NATIVE_GENERIC=0
# compat7: the same foreign-thread callbacks through LLVM reverse thunks (thunk.rs reverse:
# cb_enter/cb_leave borrow the VM like the generic path's foreign::with_vm).
# compat4: ffi callbacks invoked from foreign pthreads while the VM thread is in a
# blocking: true call (CRuby ffi semantics: the callback runs Ruby code, the foreign
# thread waits for its result). C helper: compat4_foreign_cb.c, built here with cc.
require "ffi"
src = File.join(__dir__, "compat4_foreign_cb.c")
so = "/tmp/compat4_foreign_cb_#{Process.pid}.so"
system("cc", "-shared", "-fPIC", "-O1", "-o", so, src, "-lpthread") or abort "cc failed"
module FT
  extend FFI::Library
end
FT.ffi_lib so
FT.module_eval do
  callback :cb, [:long], :long
  attach_function :call_in_thread, [:cb, :long], :long, blocking: true
  attach_function :call_in_threads, [:cb, :long], :long, blocking: true
  attach_function :call_here, [:cb, :long], :long
end
seen = []
cb = proc do |x|
  s = "v" * (x + 1)            # allocates on the foreign thread
  a = Array.new(50) { |i| "#{i}-#{x}" }
  seen << a.size
  x * 2 + s.size
end
p FT.call_here(cb, 5)
p FT.call_in_thread(cb, 5)
p FT.call_in_threads(cb, 8)
gc_cb = proc { |x| GC.start; Array.new(1000) { |i| i.to_s }.size + x }
p FT.call_in_thread(gc_cb, 1)
err = proc { |x| raise ArgumentError, "boom #{x}" }
begin
  FT.call_in_thread(err, 7)
rescue ArgumentError => e
  p e.message
end
p seen.size
File.delete(so)
