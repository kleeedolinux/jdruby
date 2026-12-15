# ns/call of native calls. Usage: jdruby tests/native/bench.rb [N] [path/to/libnadd.so]
# The same loops run on CRuby through Fiddle with tests/native/bench_fiddle.rb.
N = (ARGV[0] || 10_000_000).to_i
so = ARGV[1] || "/tmp/libnadd.so"

module B
  extend Native::Library
  lib "c"
  fn :strlen, [:string], :size_t
end
libm = Native.lib("m")
cos = libm.fn(:cos, [:double], :double)
add = Native.lib(so).fn(:add, [:int, :int], :int)
jit_add = Native.compile_c("int add(int a, int b) { return a + b; }").fn(:add, [:int, :int], :int)

def bench(name)
  t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  r = yield
  dt = Process.clock_gettime(Process::CLOCK_MONOTONIC) - t
  printf("%-28s %7.2f ns/call  (%p)\n", name, dt * 1e9 / N, r)
end

s = "hello"
bench("strlen (module method)") { i = 0; x = 0; while i < N; x = B.strlen(s); i += 1; end; x }
bench("cos (Function#call)") { i = 0; x = 0.0; while i < N; x = cos.call(0.5); i += 1; end; x }
bench("add .so (Function#call)") { i = 0; x = 0; while i < N; x = add.call(i, 1); i += 1; end; x }
bench("add compile_c (call)") { i = 0; x = 0; while i < N; x = jit_add.call(i, 1); i += 1; end; x }
bench("empty loop") { i = 0; while i < N; i += 1; end; i }
