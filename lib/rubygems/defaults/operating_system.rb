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

  # Bundled gems are installed as gems under <stdlib>/gems/4.0.0 (tools/stdlib_sync.sh), the
  # equivalent of CRuby's Gem.default_dir: part of the default gem path (compat4).
  JDRUBY_BUNDLED_GEMS_DIR = $LOAD_PATH.map { |d| File.join(d.to_s, "gems", RbConfig::CONFIG["ruby_version"]) }
                                      .find { |g| File.directory?(File.join(g, "specifications")) }

  JDRUBY_LIB_DIR = File.expand_path("../..", __dir__)

  class << self
    # Activated gems go after -I/RUBYLIB entries, as in CRuby (there: before site_ruby).
    # jdruby's $LOAD_PATH has no sitelibdir, so RubyGems' own lookup returned nil and gems
    # were unshifted in front of -I (puma's `ruby -Ilib bin/puma` loaded lib/puma twice).
    # They go after jdruby's own lib/ (its replacements of stdlib/bundled libraries that
    # cannot work here, e.g. lib/power_assert.rb, must win over the bundled gem: test-unit
    # activates power_assert-3.x, which needs RubyVM) and before the stdlib directory.
    def load_path_insert_index
      $LOAD_PATH.each_with_index do |path, i|
        return i if path.instance_variable_defined?(:@gem_prelude_index)
      end
      own = $LOAD_PATH.index { |p| File.expand_path(p.to_s) == JDRUBY_LIB_DIR }
      return own + 1 if own
      $LOAD_PATH.index(RbConfig::CONFIG["sitelibdir"])
    end

    alias_method :jdruby_orig_default_path, :default_path
    def default_path
      path = jdruby_orig_default_path
      path << JDRUBY_BUNDLED_GEMS_DIR if JDRUBY_BUNDLED_GEMS_DIR && !path.include?(JDRUBY_BUNDLED_GEMS_DIR)
      path
    end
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
