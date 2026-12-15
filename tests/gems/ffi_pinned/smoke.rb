# Run under `bundle exec`: the lockfile pins the real ffi 1.17.2; jdruby must use its
# built-in FFI (no ffi_c build). Expected output: 1.17.2 / 5 / ok
require "ffi"
puts Gem.loaded_specs["ffi"].version
module LibC
  extend FFI::Library
  ffi_lib FFI::Library::LIBC
  attach_function :strlen, [:string], :size_t
end
puts LibC.strlen("hello")
puts "ok"
