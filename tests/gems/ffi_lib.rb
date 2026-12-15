# ffi gem surface used by real gems (built-in FFI, default gem ffi-1.17.99): attach_function,
# callbacks (qsort), Struct with instance size/offset_of, AutoPointer, ManagedStruct,
# MemoryPointer arrays, typedef, errno. Prints one "ok"/"FAIL" line per step.
require "ffi"
def step(name)
  r = yield
  puts r ? "ok #{name}" : "FAIL #{name}"
rescue Exception => e
  puts "FAIL #{name}: #{e.class}: #{e.message}"
end
module LibC
  extend FFI::Library
  ffi_lib FFI::Library::LIBC
  typedef :ulong, :my_size
  attach_function :strlen, [:string], :my_size
  attach_function :getpid, [], :int
  callback :cmp, [:pointer, :pointer], :int
  attach_function :qsort, [:pointer, :ulong, :ulong, :cmp], :void
  attach_function :malloc, [:ulong], :pointer
  attach_function :free, [:pointer], :void
  attach_function :close, [:int], :int
end
class Tm < FFI::Struct
  layout :sec, :int, :min, :int, :hour, :int
end
class Owned < FFI::ManagedStruct
  layout :v, :long
  def self.release(ptr) = LibC.free(ptr)
end
step("Gem spec ffi") { Gem::Specification.find_by_name("ffi").version.to_s == FFI::VERSION } if defined?(Gem)
step("attach_function strlen") { LibC.strlen("hello") == 5 }
step("getpid") { LibC.getpid == Process.pid }
step("qsort callback") do
  p = FFI::MemoryPointer.new(:int, 5)
  p.write_array_of_int([5, 3, 9, 1, 4])
  LibC.qsort(p, 5, 4, proc { |a, b| a.read_int <=> b.read_int })
  p.read_array_of_int(5) == [1, 3, 4, 5, 9]
end
step("Struct size/offset") { t = Tm.new; t[:min] = 7; Tm.size == 12 && t.size == 12 && t.offset_of(:hour) == 8 && t[:min] == 7 }
step("ManagedStruct") { Owned.new(LibC.malloc(8)).is_a?(FFI::Struct) }
step("AutoPointer") do
  freed = false
  ap = FFI::AutoPointer.new(LibC.malloc(16), ->(ptr) { freed = true; LibC.free(ptr) })
  ap.free
  freed
end
step("errno") { LibC.close(-1) == -1 && FFI.errno == 9 }
