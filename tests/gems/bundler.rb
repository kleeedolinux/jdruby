# bundler smoke: resolve a small Gemfile against the test GEM_HOME (--local: the
# reference has no openssl, so no network), write Gemfile.lock, Bundler.setup, require.
require "tmpdir"
require "fileutils"
dir = File.join(ENV.fetch("GEM_HOME"), "..", "bundler-smoke-#{RUBY_ENGINE}")
FileUtils.rm_rf(dir)
FileUtils.mkdir_p(dir)
Dir.chdir(dir)
File.write("Gemfile", <<~G)
  source "https://rubygems.org"
  gem "rack"
  gem "mustermann"
G
ENV["BUNDLE_GEMFILE"] = File.join(dir, "Gemfile")
ENV["BUNDLE_USER_HOME"] = File.join(dir, ".bundle-home")
require "bundler"
require "bundler/cli"
begin
  Bundler::CLI.start(%w[install --local --quiet])
rescue SystemExit => e
  puts "install exit #{e.status}"
end
lock = File.read("Gemfile.lock")
puts lock.lines.grep(/^    \S/).map { _1.sub(/\(.*\)/, "(V)") }.sort.uniq
puts lock[/DEPENDENCIES.*?\n\n/m]
Bundler.reset!
require "bundler/setup"
require "rack"
require "mustermann"
p Rack::VERSION.is_a?(String), Mustermann.new("/a/:b").params("/a/c")
p $LOAD_PATH.count { _1.include?("/gems/rack-") }
