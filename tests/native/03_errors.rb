# Errors: arity, types, ranges, missing symbols/libraries, NULL, bounds, use after free,
# exceptions raised inside callbacks.
def t
  r = yield
  puts "ok #{r.inspect}"
rescue Exception => e
  puts "#{e.class}: #{e.message.gsub(/0x[0-9a-f]+/, "0xADDR")}"
end

libc = Native.lib("c")
strlen = libc.fn(:strlen, [:string], :size_t)
abs = libc.fn(:abs, [:int], :int)
cc = Native.compile_c(<<~C)
  #include <stdint.h>
  int8_t i8(int8_t x) { return x; }
  unsigned u32(unsigned x) { return x; }
  double d(double x) { return x; }
  void *nullp(void) { return 0; }
  int apply(int (*f)(int), int x) { return f(x) + f(x + 1); }
C
i8 = cc.fn(:i8, [:int8], :int8)
u32 = cc.fn(:u32, [:uint32], :uint32)
dd = cc.fn(:d, [:double], :double)

t { strlen.call }
t { strlen.call("a", "b") }
t { strlen.call(5) }
t { strlen.call("a\0b") }
t { abs.call("5") }
t { abs.call(nil) }
t { abs.call(2**31) }
t { abs.call(-2**31 - 1) }
t { abs.call(2**64) }
t { abs.call(3.9) }
t { i8.call(128) }
t { i8.call(-129) }
t { u32.call(2**32) }
t { dd.call("1.0") }
t { dd.call(nil) }
t { dd.call(3) }
t { dd.call(2**70) }
t { libc.fn(:no_such_function_xyz, [], :void) }
t { Native.lib("no_such_library_xyz") }
t { libc.fn(:abs, [:int], :no_such_type) }
t { libc.fn(:abs, [:void], :int) }

np = cc.fn(:nullp, [], :pointer).call
t { np.null? }
t { np.get(:int, 0) }
t { np.to_s }
t { Native::Pointer::NULL.put(:int, 0, 1) }

b = Native.alloc(8)
t { b.put(:int64, 0, 1); b.get(:int64, 0) }
t { b.get(:int64, 1) }
t { b.get(:int32, -1) }
t { b.put(:int32, 6, 1) }
t { (b + 4).get(:int64, 0) }
t { b + 9 }
t { b.slice(4, 8) }
t { b.get_bytes(0, 9) }
t { b.put_bytes(0, "123456789") }
t { b.put_bytes(0, "abc", true); b.read_string }
t { b.put_bytes(0, "abcdefgh"); b.read_string }
m = Native.malloc(4)
t { m.put(:int, 0, 7); m.get(:int, 0) }
t { m.free }
t { m.get(:int, 0) }
t { m.free }
t { strlen.call(m) }

apply = cc.fn(:apply, [[:callback, [:int], :int], :int], :int)
t { apply.call(proc { |x| x * 2 }, 5) }
t { apply.call(proc { |x| raise ArgumentError, "boom #{x}" }, 5) }
t { apply.call(proc { |x| "not an int" }, 5) }
t { apply.call(proc { |x| x }, 5) }
t { apply.call(42, 1) }

class P2 < Native::Struct
  layout :a, :int
end
t { cc.fn(:i8, [P2], :int).call(5) }
t { P2.new.zzz }
t { P2.new[:zzz] }
