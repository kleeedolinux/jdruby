# Reference: the loops of bench.rb on CRuby through Fiddle (and the ffi gem when installed).
require "fiddle"
N = (ARGV[0] || 10_000_000).to_i
so = ARGV[1] || "/tmp/libnadd.so"
strlen = Fiddle::Function.new(Fiddle.dlopen(nil)["strlen"], [Fiddle::TYPE_VOIDP], Fiddle::TYPE_SIZE_T)
cos = Fiddle::Function.new(Fiddle.dlopen("libm.so.6")["cos"], [Fiddle::TYPE_DOUBLE], Fiddle::TYPE_DOUBLE)
add = Fiddle::Function.new(Fiddle.dlopen(so)["add"], [Fiddle::TYPE_INT, Fiddle::TYPE_INT], Fiddle::TYPE_INT)

def bench(name)
  t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  r = yield
  dt = Process.clock_gettime(Process::CLOCK_MONOTONIC) - t
  printf("%-28s %7.2f ns/call  (%p)\n", name, dt * 1e9 / N, r)
end
s = "hello"
bench("fiddle strlen") { i = 0; x = 0; while i < N; x = strlen.call(s); i += 1; end; x }
bench("fiddle cos") { i = 0; x = 0.0; while i < N; x = cos.call(0.5); i += 1; end; x }
bench("fiddle add .so") { i = 0; x = 0; while i < N; x = add.call(i, 1); i += 1; end; x }
bench("empty loop") { i = 0; while i < N; i += 1; end; i }
begin
  require "ffi"
  module F
    extend FFI::Library
    ffi_lib FFI::Library::LIBC
    attach_function :strlen, [:string], :size_t
  end
  bench("ffi gem strlen") { i = 0; x = 0; while i < N; x = F.strlen(s); i += 1; end; x }
rescue LoadError
  puts "ffi gem: not installed"
end
