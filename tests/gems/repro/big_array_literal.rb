# Reduction of repro/mail_parser.rb (mail's address_lists_parser.rb has an array literal of
# ~230k integers, lines 1626-30350): load files with one huge array literal.
# Reference prints the sizes for every N.
require "tmpdir"
Dir.mktmpdir do |d|
  (ENV["NS"] || "1000,10000,50000,100000,250000").split(",").map(&:to_i).each do |n|
    f = "#{d}/a#{n}.rb"
    body = (0...n).map { |i| (i % 3000).to_s }.each_slice(8).map { "  " + _1.join(", ") }.join(",\n")
    File.write(f, "module M#{n}\n  class << self\n    attr_accessor :t\n  end\n  self.t = [\n#{body}\n  ]\nend\n")
    $stdout.print "#{n}: "
    $stdout.flush
    load f
    p Object.const_get("M#{n}").t.size
  end
end
