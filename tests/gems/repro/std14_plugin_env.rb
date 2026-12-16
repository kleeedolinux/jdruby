# Run from a generated plugin dir: what env does bin/test get under with_unbundled_env, and does it pass?
#   jdruby -rbundler/setup std14_plugin_env.rb <plugin dir>
require "bundler"
Dir.chdir(ARGV[0]) do
  Bundler.with_unbundled_env do
    p ENV.to_h.select { |k, _| k =~ /BUNDLE|RUBY|GEM|JDRUBY/ }
    out = `bin/test 2>&1`
    puts out.lines.first(30).join
    p $?.success?
  end
end
