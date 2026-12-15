# bundle install --local -> definition.rb:783 `undefined method 'version' for Array`:
# instrument the resolver result (run from a scratch dir under the gem test home).
require "tmpdir"
require "fileutils"
dir = File.join(ENV.fetch("GEM_HOME"), "..", "bundler-probe-#{RUBY_ENGINE}-#{defined?(JDRUBY_VERSION) ? "jd" : "ref"}")
FileUtils.rm_rf(dir)
FileUtils.mkdir_p(dir)
Dir.chdir(dir)
File.write("Gemfile", "source \"https://rubygems.org\"\ngem \"rack\"\n")
ENV["BUNDLE_GEMFILE"] = File.join(dir, "Gemfile")
ENV["BUNDLE_USER_HOME"] = File.join(dir, ".bundle-home")
require "bundler"
require "bundler/cli"
require "bundler/resolver"
module Probe
  def to_specs(*a)
    r = super
    p [:to_specs, self.class, r.class, r.map(&:class)]
    r
  end
end
Bundler::Resolver::Candidate.prepend(Probe)
module Probe2
  def specs_with_additional_variants_from(*a)
    p [:swav_in, @specs.map(&:class)]
    r = super
    p [:swav_out, r.class, r.to_a.map(&:class)]
    r
  end
  def tsort
    r = super
    p [:tsort, r.map(&:class)]
    r
  end
  def find(*a, &b)
    r = super
    p [:find, r.class, @specs.map(&:class), method(:each).owner]
    each { |x| p [:each_yields, x.class] }
    r
  end
  def tsort_each_node
    super { |s| p [:node, s.class]; yield s }
  end
end
Bundler::SpecSet.prepend(Probe2)
begin
  Bundler::CLI.start(%w[install --local --quiet])
rescue SystemExit => e
  puts "install exit #{e.status}"
rescue Exception => e
  puts "#{e.class}: #{e.message[0, 200]}"
end
