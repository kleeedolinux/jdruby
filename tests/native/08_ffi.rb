# ffi-gem style code (the gem is not installed for the reference; values checked by hand).
require "ffi"

module C
  extend FFI::Library
  ffi_lib FFI::Library::LIBC
  attach_function :strlen, [:string], :size_t
  attach_function :c_abs, :abs, [:int], :int
  attach_function :getpid, [], :int
  attach_function :sprintf, [:pointer, :string, :varargs], :int
  callback :compare, [:pointer, :pointer], :int
  attach_function :qsort, [:pointer, :size_t, :size_t, :compare], :void
  attach_function :gettimeofday, [:pointer, :pointer], :int
  attach_function :strerror, [:int], :string
  attach_function :malloc, [:size_t], :pointer
  attach_function :free, [:pointer], :void
  enum :whence, [:seek_set, 0, :seek_cur, :seek_end]
  attach_function :open, [:string, :int], :int
  attach_function :lseek, [:int, :long, :whence], :long
  attach_function :close, [:int], :int
end

class Timeval < FFI::Struct
  layout :tv_sec, :long, :tv_usec, :long
end

p C.strlen("ffi works")
p C.c_abs(-12)
p C.getpid == Process.pid
buf = FFI::MemoryPointer.new(:char, 64)
n = C.sprintf(buf, "%s=%d", :string, "n", :int, 5)
p n, buf.read_string
tv = Timeval.new
p C.gettimeofday(tv, nil), tv[:tv_sec] > 1_600_000_000, Timeval.size
p C.strerror(2)
m = C.malloc(16)
p m.class
m.write_int32(77)
p m.read_int32
C.free(m)
ints = FFI::MemoryPointer.new(:int32, 5)
ints.write_array_of_int32([5, 1, 4, 2, 3])
C.qsort(ints, 5, 4, ->(a, b) { a.read_int32 <=> b.read_int32 })
p ints.read_array_of_int32(5)
fd = C.open("/etc/passwd", 0)
p C.lseek(fd, 0, :seek_end) == File.size("/etc/passwd"), C.lseek(fd, 3, :seek_set)
p C.close(fd)
p FFI::Type::INT32, FFI.type_size(:pointer), FFI::Platform::ADDRESS_SIZE
begin
  Module.new do
    extend FFI::Library
    ffi_lib "c"
    attach_function :no_such_func_ffi_xyz, [], :void
  end
rescue FFI::NotFoundError => e
  p e.class.ancestors.include?(LoadError)
end
p FFI::MemoryPointer.from_string("hey").read_string
