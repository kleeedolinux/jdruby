# GC: callbacks that allocate (run with JDRUBY_GC_STRESS=1 too), procs kept alive only
# by the native side, auto-freed buffers, structs returned by value, derived pointers.
module LibC
  extend Native::Library
  lib "c"
  fn :qsort, [:pointer, :size_t, :size_t, callback([:pointer, :pointer], :int)], :void
end

def rss_kb = File.read("/proc/self/status")[/VmRSS:\s+(\d+)/, 1].to_i

n = 300
vals = (0...n).map { |i| (i * 7919) % 1000 }
arr = Native.alloc(8 * n)
arr.put_array(:int64, 0, vals)
garbage = []
LibC.qsort(arr, n, 8, proc { |a, b|
  garbage << "x#{a.get(:int64)}" * 3       # allocate inside the callback
  garbage.shift if garbage.size > 50
  [a.get(:int64), :pad].first <=> b.get(:int64)
})
p arr.get_array(:int64, 0, n) == vals.sort

# a callback whose Proc is only referenced from native code
cb = Native.callback([:int], :int) { |x| ("y" * x).size + 1 }
cbp = cb.address
cb = nil
GC.start
apply = Native.compile_c("int apply(int (*f)(int), int x) { return f(x); }").fn(:apply, [:pointer, :int], :int)
p apply.call(Native::Pointer.new(cbp), 41)

class Pair < Native::Struct
  layout :a, :int64, :b, :int64
end
mk = Native.compile_c("typedef struct { long a, b; } P; P mk(long a, long b) { P p = {a, b}; return p; }").fn(:mk, [:int64, :int64], Pair)
sum = 0
20_000.times { |i| pr = mk.call(i, -i); sum += pr.a + pr.b + (pr.a - i) }
p sum

# auto-freed buffers are reclaimed by the GC (no leak)
before = rss_kb
200.times do
  200.times { Native.alloc(16 * 1024).put(:int, 0, 1) }
  GC.start
end
grew = rss_kb - before
p grew < 100_000   # 640 MB allocated in total
# derived pointers keep their base alive
base = Native.alloc(64)
base.put(:int, 60, 1234)
tail = base + 60
base = nil
GC.start
5000.times { "garbage" * 10 }
p tail.get(:int, 0), tail.size
p Native.alloc(8).autorelease?, Native.malloc(8).tap(&:free).freed?
