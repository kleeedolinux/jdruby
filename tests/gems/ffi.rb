# ffi: which implementation loads (gem vs jdruby-native's compatibility layer) and a libc call
require "ffi"
module LibC
  extend FFI::Library
  ffi_lib FFI::Library::LIBC
  attach_function :strlen, [:string], :size_t
  attach_function :abs, [:int], :int
end
p LibC.strlen("hello"), LibC.abs(-7)
p FFI::MemoryPointer.new(:int, 2).tap { _1.write_array_of_int([3, 4]) }.read_array_of_int(2)
p FFI::Pointer.size
