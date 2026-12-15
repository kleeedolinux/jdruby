# spec9: Coverage reports a file loaded while measuring
require "coverage"
require "tmpdir"
Dir.mktmpdir do |d|
  f = File.join(d, "cov_probe.rb")
  File.write(f, "a = 1\nb = [a,\n  2].map { |x| x }\np b\n")
  Coverage.start(lines: true)
  load f
  r = Coverage.result
  # (counts are not compared: JDRUBY_TIER=2 reports 0 counts, routed to cg15)
  p r.key?(f), r[f][:lines].size, r[f][:lines].map(&:nil?)
end
