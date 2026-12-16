# Dir.glob micro-benchmark: a Rails-like app tree (about 54 matches), Rails' file-watcher style
# pattern. Prints the ms per glob (best of 5 rounds of N globs).
#   jdruby std14_glob_bench.rb [N]
require "tmpdir"
require "fileutils"
n = (ARGV[0] || 200).to_i
Dir.mktmpdir do |d|
  %w[app/models app/controllers app/views/posts app/views/authors app/views/layouts app/helpers app/jobs
     app/mailers app/views/post_mailer config/initializers config/locales lib/tasks db/migrate].each { FileUtils.mkdir_p(File.join(d, _1)) }
  6.times { |i| File.write(File.join(d, "app/models/m#{i}.rb"), "") }
  6.times { |i| File.write(File.join(d, "app/controllers/c#{i}.rb"), "") }
  %w[posts authors].each { |v| 8.times { |i| File.write(File.join(d, "app/views/#{v}/v#{i}.html.erb"), "") } }
  3.times { |i| File.write(File.join(d, "app/views/layouts/l#{i}.html.erb"), "") }
  4.times { |i| File.write(File.join(d, "app/helpers/h#{i}.rb"), "") }
  %w[jobs mailers].each { |v| 2.times { |i| File.write(File.join(d, "app/#{v}/x#{i}.rb"), "") } }
  12.times { |i| File.write(File.join(d, "config/initializers/i#{i}.rb"), "") }
  2.times { |i| File.write(File.join(d, "config/locales/l#{i}.yml"), "") }
  pat = "#{d}/{app,config,lib,db}/**/*.{rb,erb,yml,rake}"
  cnt = Dir.glob(pat).size
  best = 5.times.map {
    t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
    n.times { Dir.glob(pat) }
    (Process.clock_gettime(Process::CLOCK_MONOTONIC) - t) * 1000.0 / n
  }.min
  puts "matches=#{cnt} ms_per_glob=#{best.round(3)}"
end
