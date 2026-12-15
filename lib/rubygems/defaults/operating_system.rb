# frozen_string_literal: true
# JDRuby: default gem specifications ship with jdruby's lib/ (lib/jdruby/gems), so
# Gem.bin_path("bundler", "bundle", Bundler::VERSION) resolves the default bundler like
# CRuby's specifications/default does (bundler/shared_helpers.rb bundle_bin_path, used by
# `require "bundler/setup"` and `bundle exec`). Only bundler is listed: the other stdlib
# default gems need no executables, and their files are found through $LOAD_PATH anyway.
module Gem
  JDRUBY_DEFAULT_GEMS_DIR = File.expand_path("../../jdruby/gems", __dir__)

  def self.default_specifications_dir
    File.join(JDRUBY_DEFAULT_GEMS_DIR, "specifications", "default")
  end
end

# JDRuby: FFI is built in (crates/jdruby-native, feature "jdruby/ffi_builtin"), like on
# JRuby/TruffleRuby. A lockfile pinning a real ffi release (1.17.x) still installs that gem:
# skip its C extension build and make its lib/ffi.rb forward to the built-in, so any pinned
# ffi version works without compiling ffi_c. (Same for plain `gem install ffi`.)
if defined?(Gem.pre_install)
  Gem.pre_install do |installer|
    spec = installer.spec
    spec.extensions = [] if spec.name == "ffi"
    true
  end
  Gem.post_install do |installer|
    spec = installer.spec
    if spec.name == "ffi"
      f = File.join(spec.gem_dir, "lib", "ffi.rb")
      File.write(f, "# JDRuby: FFI is built in (lib/rubygems/defaults/operating_system.rb).\nrequire \"jdruby/ffi_builtin\"\n")
    end
  end
end

# CRuby's gem_prelude loads bundled_gems.rb at boot: stdlib files such as cgi.rb
# (`warn ..., uplevel: Gem::BUNDLED_GEMS.uplevel if $VERBOSE`) reference it directly.
# Loaded on first reference here (actionview test_case_test, actionpack system_testing).
Gem.autoload(:BUNDLED_GEMS, "bundled_gems") unless defined?(Gem::BUNDLED_GEMS)
