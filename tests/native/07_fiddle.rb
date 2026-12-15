# A plain Fiddle script: runs unchanged on CRuby (reference) and JDRuby; outputs must match.
require "fiddle"
require "fiddle/import"

libc = Fiddle.dlopen(nil)
strlen = Fiddle::Function.new(libc["strlen"], [Fiddle::TYPE_VOIDP], Fiddle::TYPE_SIZE_T)
p strlen.call("hello fiddle")
libm = Fiddle.dlopen("libm.so.6")
pow = Fiddle::Function.new(libm["pow"], [Fiddle::TYPE_DOUBLE, Fiddle::TYPE_DOUBLE], Fiddle::TYPE_DOUBLE)
p pow.call(3.0, 4.0)
abs = Fiddle::Function.new(libc["abs"], [Fiddle::TYPE_INT], Fiddle::TYPE_INT)
p abs.call(-7)
getenv = Fiddle::Function.new(libc["getenv"], [Fiddle::TYPE_VOIDP], Fiddle::TYPE_VOIDP)
r = getenv.call("HOME")
p r.class, r.to_s == ENV["HOME"]
p getenv.call("NO_SUCH_VAR_FIDDLE_X").null?

snprintf = Fiddle::Function.new(libc["snprintf"], [Fiddle::TYPE_VOIDP, Fiddle::TYPE_SIZE_T, Fiddle::TYPE_VOIDP, Fiddle::TYPE_VARIADIC], Fiddle::TYPE_INT)
buf = Fiddle::Pointer.malloc(64, Fiddle::RUBY_FREE)
n = snprintf.call(buf, 64, "%d+%d=%s", Fiddle::TYPE_INT, 2, Fiddle::TYPE_INT, 3, Fiddle::TYPE_VOIDP, "five")
p n, buf.to_s

ptr = Fiddle::Pointer.malloc(16, Fiddle::RUBY_FREE)
ptr[0, 5] = "abcde"
p ptr[0, 5], ptr[1], ptr.size
p (ptr + 2).to_s(3)
p Fiddle::Pointer["xyz"].to_s
p Fiddle::NULL.null?, Fiddle::SIZEOF_VOIDP, Fiddle::SIZEOF_INT, Fiddle::SIZEOF_LONG

begin
  libc["no_such_symbol_fiddle_xyz"]
rescue Fiddle::DLError => e
  p e.class
end

qsort = Fiddle::Function.new(libc["qsort"], [Fiddle::TYPE_VOIDP, Fiddle::TYPE_SIZE_T, Fiddle::TYPE_SIZE_T, Fiddle::TYPE_VOIDP], Fiddle::TYPE_VOID)
arr = Fiddle::Pointer.malloc(4 * 6, Fiddle::RUBY_FREE)
arr[0, 24] = [9, 4, 7, 1, 8, 2].pack("l*")
cmp = Fiddle::Closure::BlockCaller.new(Fiddle::TYPE_INT, [Fiddle::TYPE_VOIDP, Fiddle::TYPE_VOIDP]) do |a, b|
  a[0, 4].unpack1("l") <=> b[0, 4].unpack1("l")
end
qsort.call(arr, 6, 4, cmp)
p arr[0, 24].unpack("l*")

class Doubler < Fiddle::Closure
  def call(x) = x * 2
end
d = Doubler.new(Fiddle::TYPE_INT, [Fiddle::TYPE_INT])
f = Fiddle::Function.new(d, [Fiddle::TYPE_INT], Fiddle::TYPE_INT)
p f.call(21)

module LibC
  extend Fiddle::Importer
  dlload Fiddle.dlopen(nil)
  typealias "my_size", "unsigned long"
  extern "my_size strlen(const char*)"
  extern "int atoi(const char *s)"
  extern "double atof(const char*)"
  extern "char *strchr(const char *s, int c)"
  extern "int snprintf(char *, size_t, const char *, ...)"
  Timeval = struct(["long tv_sec", "long tv_usec"])
  extern "int gettimeofday(void *, void *)"
end
p LibC.strlen("importer")
p LibC.atoi("31337")
p LibC.atof("2.5")
p LibC.strchr("find-me", "-".ord).to_s
tv = LibC::Timeval.malloc
p LibC.gettimeofday(tv, nil), tv.tv_sec > 1_600_000_000, LibC::Timeval.size
b2 = Fiddle::Pointer.malloc(32, Fiddle::RUBY_FREE)
LibC.snprintf(b2, 32, "%s|%ld", :const_string, "v", :long, 99)
p b2.to_s
p LibC.sizeof("int"), LibC.sizeof("void*")
