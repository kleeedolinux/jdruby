# bundler, jd only (needs network + openssl): `bundle install` from rubygems.org into a local
# path for a Gemfile with rack + puma, then `bundle exec ruby -e`, then Bundler.require.
# Run: GEM_HOME=... jdruby tests/gems/bundler_net.rb <jdruby binary>
require "fileutils"
require "rbconfig"
$stdout.sync = true
jd = ARGV[0] || RbConfig.ruby
dir = File.expand_path("../bundler-net-#{RUBY_ENGINE}", ENV.fetch("GEM_HOME"))
FileUtils.rm_rf(dir)
FileUtils.mkdir_p(dir)
Dir.chdir(dir)
File.write("Gemfile", <<~G)
  source "https://rubygems.org"
  gem "rack", "~> 3.1"
  gem "puma"
G
env = { "BUNDLE_GEMFILE" => File.join(dir, "Gemfile"), "BUNDLE_PATH" => File.join(dir, "vendor"),
        "BUNDLE_USER_HOME" => File.join(dir, ".bh"), "BUNDLE_JOBS" => "1" }
bundle = Gem.bin_path("bundler", "bundle", (require "bundler/version"; Bundler::VERSION))
def sh(env, *cmd)
  out = IO.popen(env, cmd, err: [:child, :out], &:read)
  [$?.exitstatus, out]
end
rc, out = sh(env, jd, bundle, "install")
puts "install rc=#{rc}"
puts out.lines.grep(/Bundle complete|Installing|Fetching|rror/).first(8)
puts File.read("Gemfile.lock").lines.grep(/^    (rack|puma|nio4r) /).sort
rc, out = sh(env, jd, bundle, "exec", jd, "-e", 'require "rack"; require "puma"; p [Rack.release.class, Puma::Const::PUMA_VERSION.class, $LOAD_PATH.count { _1.include?("/vendor/") } > 0]')
puts "exec rc=#{rc}", out.lines.last(3)
rc, out = sh(env, jd, "-e", 'require "bundler"; Bundler.require; p [defined?(Rack::Builder), defined?(Puma::Server)]')
puts "require rc=#{rc}", out.lines.last(3)
