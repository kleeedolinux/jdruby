# The `gem` command for jdruby and the reference (the reference install has no bin/gem).
#   jdruby -O0 tests/gems/gem.rb install rack
begin
  require "openssl" # jdruby: works around the defined?(OpenSSL::SSL) autoload bug (rt6); the reference has no openssl
rescue LoadError
end
require "rubygems"
require "rubygems/gem_runner"
# tools/gemtest.sh shares one GEM_HOME between jdruby and the reference: built extensions
# must stay in extensions/<platform>/..., not be copied into the (shared) gem lib dir.
# (GemRunner rebuilds Gem.configuration from argv, so patch every ConfigFile.)
require "rubygems/config_file"
class Gem::ConfigFile
  alias_method :__gemtest_init, :initialize
  def initialize(*a)
    __gemtest_init(*a)
    @install_extension_in_lib = false
  end
end
Gem::GemRunner.new.run ARGV.clone
