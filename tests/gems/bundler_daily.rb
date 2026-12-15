# Bundler as a daily driver, jd only (network): Gemfile with groups, a path gem, a git gem
# (local repo), install, re-install with Gemfile.lock present (+ frozen), bundle update,
# bundle exec rake / rspec, binstubs, Bundler.setup time.
# Run: GEM_HOME=... jdruby tests/gems/bundler_daily.rb <jdruby binary>
require "fileutils"
require "rbconfig"
$stdout.sync = true
jd = ARGV[0] || RbConfig.ruby
dir = File.expand_path("../bundler-daily-#{RUBY_ENGINE}", ENV.fetch("GEM_HOME"))
FileUtils.rm_rf(dir)
FileUtils.mkdir_p(dir)
Dir.chdir(dir)
def mkgem(root, name, body)
  FileUtils.mkdir_p("#{root}/lib")
  File.write("#{root}/#{name}.gemspec", <<~S)
    Gem::Specification.new do |s|
      s.name = #{name.dump}; s.version = "0.1.0"; s.summary = "t"; s.authors = ["t"]
      s.files = ["lib/#{name}.rb"]; s.require_paths = ["lib"]
    end
  S
  File.write("#{root}/lib/#{name}.rb", body)
end
mkgem("#{dir}/localgem", "localgem", "module Localgem; V = :path; end\n")
mkgem("#{dir}/gitgem", "gitgem", "module Gitgem; V = :git; end\n")
def sh(env, *cmd, chdir: Dir.pwd)
  out = IO.popen(env, cmd, err: [:child, :out], chdir: chdir, &:read)
  [$?.exitstatus, out]
end
git = %w[git -c user.email=t@t -c user.name=t]
sh({}, *git, "init", "-q", chdir: "gitgem")
sh({}, *git, "add", ".", chdir: "gitgem")
p git_commit: sh({}, *git, "commit", "-qm", "init", chdir: "gitgem")[0]
File.write("Gemfile", <<~G)
  source "https://rubygems.org"
  gem "rake"
  gem "rack", "3.1.8"
  gem "localgem", path: "localgem"
  gem "gitgem", git: "#{dir}/gitgem"
  group :test do
    gem "rspec-core"
    gem "rspec-expectations"
  end
  group :never, optional: true do
    gem "multi_json"
  end
G
File.write("Rakefile", "task(:hi) { require 'localgem'; require 'gitgem'; p [Localgem::V, Gitgem::V] }\n")
FileUtils.mkdir_p("spec")
File.write("spec/a_spec.rb", "RSpec.describe('x') { it('adds') { expect(1 + 1).to eq(2) } }\n")
env = { "BUNDLE_GEMFILE" => File.join(dir, "Gemfile"), "BUNDLE_PATH" => File.join(dir, "vendor"),
        "BUNDLE_USER_HOME" => File.join(dir, ".bh"), "BUNDLE_JOBS" => "1", "BUNDLE_WITHOUT" => "never",
        "PATH" => "#{File.dirname(File.expand_path(jd))}:#{ENV["PATH"]}" } # binstubs: #!/usr/bin/env jdruby
bundle = Gem.bin_path("bundler", "bundle", (require "bundler/version"; Bundler::VERSION))
step = lambda do |name, *args, e: env|
  t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
  rc, out = sh(e, jd, *args)
  dt = Process.clock_gettime(Process::CLOCK_MONOTONIC) - t
  puts "#{name} rc=#{rc} #{format('%.2f', dt)}s"
  puts out.lines.reject { _1 =~ /warning:/ }.last(4).map { "  " + _1 } if rc != 0 || ENV["V"]
  out
end
step.("install", bundle, "install")
puts File.read("Gemfile.lock").lines.grep(/^    (rack|rake|localgem|gitgem|rspec-core) /).map(&:strip).sort.inspect
step.("install again (lock present)", bundle, "install")
step.("install --frozen", bundle, "install", e: env.merge("BUNDLE_FROZEN" => "true"))
o = step.("exec rake hi", bundle, "exec", "rake", "hi")
puts o.lines.last
o = step.("exec rspec", bundle, "exec", "rspec", "spec/a_spec.rb")
puts o.lines.grep(/examples?, /).first
step.("binstubs rake", bundle, "binstubs", "rake")
o = step.("bin/rake hi", "bin/rake", "hi")
puts o.lines.last
File.write("Gemfile", File.read("Gemfile").sub('"rack", "3.1.8"', '"rack", "~> 3.1"'))
step.("update rack", bundle, "update", "rack")
puts File.read("Gemfile.lock").lines.grep(/^    rack /).map(&:strip).inspect
step.("Bundler.setup", "-e", "p defined?(MultiJson).nil?;" + 't = Process.clock_gettime(Process::CLOCK_MONOTONIC); require "bundler/setup"; ' \
      'printf("setup %.3fs\n", Process.clock_gettime(Process::CLOCK_MONOTONIC) - t); require "rack"; require "gitgem"; p Rack.release, Gitgem::V')
  .then { puts _1.lines.last(3) }
