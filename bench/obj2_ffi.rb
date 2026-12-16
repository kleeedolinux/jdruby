# obj2: does one FFI attach_function pull libLLVM into the process?
require "ffi"
module ObjTwoC
  extend FFI::Library
  ffi_lib FFI::Library::LIBC
  attach_function :getpid, [], :int
end
p ObjTwoC.getpid > 0
