# ffi surface checked against the real ffi gem on CRuby 4.0.9 (same output):
# callbacks with struct-pointer arguments (ruby-vips argument_map), Pointer.new(type, addr),
# FFI::Type objects, char** walks with Type::POINTER.size.
require "ffi"

module C
  extend FFI::Library
  ffi_lib FFI::Library::LIBC
  class Item < FFI::Struct
    layout :key, :int, :val, :double
  end
  callback :cmp_items, [Item.ptr, Item.ptr], :int
  attach_function :qsort, [:pointer, :size_t, :size_t, :cmp_items], :void
  attach_function :strdup, [:string], :pointer
  attach_function :free, [:pointer], :void
end

n = 5
mem = FFI::MemoryPointer.new(C::Item, n)
keys = [4, 1, 3, 5, 2]
keys.each_with_index do |k, i|
  it = C::Item.new(mem + i * C::Item.size)
  it[:key] = k
  it[:val] = k * 1.5
end
classes = []
C.qsort(mem, n, C::Item.size, proc { |a, b|
  classes << a.class << b.class
  a[:key] <=> b[:key]
})
p classes.uniq
p (0...n).map { |i| C::Item.new(mem + i * C::Item.size)[:key] }
p (0...n).map { |i| C::Item.new(mem + i * C::Item.size)[:val] }

p [FFI::Type::POINTER.size, FFI::Type::INT.size, FFI::Type::DOUBLE.size, FFI::Type::UINT8.size, FFI::TYPE_INT64.size]
p FFI::Type::POINTER.is_a?(FFI::Type)

typed = FFI::Pointer.new(C::Item, mem)
p [typed.address == mem.address, typed.type_size]
p FFI::Pointer.new(:int, mem).type_size

# char** walk as ruby-vips Image#get_fields does
strs = %w[alpha beta gamma]
arr = FFI::MemoryPointer.new(:pointer, strs.size + 1)
strs.each_with_index { |s, i| arr.put_pointer(i * FFI::Type::POINTER.size, C.strdup(s)) }
arr.put_pointer(strs.size * FFI::Type::POINTER.size, FFI::Pointer::NULL)
names = []
q = arr
until (r = q.read_pointer).null?
  names << r.read_string
  C.free(r)
  q += FFI::Type::POINTER.size
end
p names

# typed accessors
m = FFI::MemoryPointer.new(:double, 4)
m.put_array_of_double(0, [1.5, 2.5, 3.5, 4.5])
p m.get_array_of_double(8, 2), m.read_array_of_double(4)
u = FFI::MemoryPointer.new(:uchar, 4)
u.put_array_of_uchar(0, [1, 2, 250, 255])
p u.read_array_of_uchar(4), u.get_uchar(2), u.get_int8(3)
u.write_uint16(513)
p u.read_uint16, u.get_array_of_uint8(0, 2)
q = FFI::MemoryPointer.new(:int64, 2).put_int64(8, -7)
p q.get_int64(8), q.read_array_of_long(2)
