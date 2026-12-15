# Native: libraries, typed functions, every scalar type, declarative form.
libm = Native.lib("m")
cos = libm.fn(:cos, [:double], :double)
p cos.call(0.0)
p cos.call(1) == Math.cos(1)
p libm.fn(:sqrtf, [:float], :float).call(2.25)
p libm.fn(:pow, [:double, :double], :double).call(2, 10)
p libm.fn(:ldexp, [:double, :int], :double).call(1.5, 4)
p libm.fn(:fabs, [:double], :double).call(-1e300)
p libm.fn(:exp, [:double], :double).call(1000.0)   # inf (heap float path)
p libm.fn(:floor, [:double], :double).call(-0.0)

module LibC
  extend Native::Library
  lib "c"
  fn :strlen, [:string], :size_t
  fn :abs, [:int], :int
  fn :labs, [:long], :long
  fn :getpid, [], :int
  fn :toupper, [:int], :int
  fn :atoi, [:string], :int
  fn :strtoul, [:string, :pointer, :int], :ulong
  fn :strtoll, [:string, :pointer, :int], :long_long
  fn :strdup, [:string], :string
  fn :strchr, [:string, :int], :pointer
  fn :memset, [:buffer, :int, :size_t], :pointer
  fn :snprintf, [:buffer, :size_t, :string, :varargs], :int
  fn :printf, [:string, :varargs], :int
  fn :qsort, [:pointer, :size_t, :size_t, callback([:pointer, :pointer], :int)], :void
  fn :getenv, [:string], :string
  fn :isdigit, [:int], :int
  fn :llabs, [:int64], :int64
end

p LibC.strlen("hello")
p LibC.strlen("")
p LibC.abs(-42)
p LibC.labs(-(2**62))
p LibC.getpid == Process.pid
p LibC.toupper("a".ord).chr
p LibC.atoi("1234xyz")
p LibC.strtoul("18446744073709551615", nil, 10)
p LibC.strtoll("-9223372036854775808", nil, 10)
p LibC.strdup("copy me")
p LibC.getenv("JDRUBY_SURELY_UNSET_VAR")
p LibC.isdigit("7".ord) != 0, LibC.isdigit("x".ord)
p LibC.llabs(-(2**63 - 1))
s = LibC.strchr("hello world", "w".ord)
p s.to_s
p s.null?, LibC.strchr("abc", "z".ord).null?

buf = "\0" * 16
LibC.memset(buf, 65, 3)
p buf[0, 4]
n = LibC.snprintf(buf, 16, "%d-%s-%.2f", 42, "x", 3.14159)
p n, buf[0, n]
n = LibC.snprintf(buf, 16, "%c%c", :int, 79, :int, 75)
p buf[0, n]
p LibC.snprintf(buf, 16, "%ld|%lu", :long, -5, :ulong, 7), buf[0, 4]

# integer widths through the C ABI (round trip through a C function pointer of each type)
cc = Native.compile_c(<<~C)
  #include <stdint.h>
  #include <stdbool.h>
  int8_t   id_i8(int8_t x)    { return x; }
  uint8_t  id_u8(uint8_t x)   { return x; }
  int16_t  id_i16(int16_t x)  { return x; }
  uint16_t id_u16(uint16_t x) { return x; }
  int32_t  id_i32(int32_t x)  { return x; }
  uint32_t id_u32(uint32_t x) { return x; }
  int64_t  id_i64(int64_t x)  { return x; }
  uint64_t id_u64(uint64_t x) { return x; }
  float    id_f(float x)      { return x; }
  double   id_d(double x)     { return x; }
  bool     not_b(bool x)      { return !x; }
  int      add(int a, int b)  { return a + b; }
  int      neg8(int8_t x)     { return -(int)x; }
  uint64_t sum8(uint8_t a, int16_t b, uint32_t c, int64_t d, float e, double f, uint16_t g, bool h) {
    return (uint64_t)(a + b + c + d + (int64_t)e + (int64_t)f + g + h);
  }
C
%w[i8 u8 i16 u16 i32 u32 i64 u64].each do |t|
  ty = { "i8" => :int8, "u8" => :uint8, "i16" => :int16, "u16" => :uint16, "i32" => :int32,
         "u32" => :uint32, "i64" => :int64, "u64" => :uint64 }[t]
  f = cc.fn("id_#{t}", [ty], ty)
  bits = t[1..].to_i
  lo, hi = t[0] == "i" ? [-(2**(bits - 1)), 2**(bits - 1) - 1] : [0, 2**bits - 1]
  p [ty, f.call(lo), f.call(hi), f.call(1)]
end
p cc.fn(:id_u8, [:uint8], :uint8).call(-1)     # unsigned accepts the negative half (wraps)
p cc.fn(:id_f, [:float], :float).call(0.5)
p cc.fn(:id_d, [:double], :double).call(2.0**-1074)
p cc.fn(:not_b, [:bool], :bool).call(false), cc.fn(:not_b, [:bool], :bool).call(nil), cc.fn(:not_b, [:bool], :bool).call(1)
p cc.fn(:add, [:int, :int], :int).call(40, 2)
p cc.fn(:neg8, [:int8], :int).call(-128)
p cc.fn(:sum8, [:uint8, :int16, :uint32, :int64, :float, :double, :uint16, :bool], :uint64).call(1, -2, 3, 4, 5.9, 6.9, 7, true)
p Native.sizeof(:size_t), Native.sizeof(:long), Native.sizeof(:short), Native.sizeof(:pointer)
