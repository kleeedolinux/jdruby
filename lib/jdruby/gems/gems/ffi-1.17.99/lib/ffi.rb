# JDRuby: the ffi default gem's lib directory. FFI is built into jdruby (feature "ffi",
# crates/jdruby-native/src/ffi.rb); this file only forwards to it when it is found first on
# $LOAD_PATH (Bundler puts gem lib dirs ahead of the built-ins).
require "jdruby/ffi_builtin"
