# rubocop config_loader.rb:81 `ERB.new(File.read(".../config/default.yml")).result` fails in
# jdruby with "(erb):2: unexpected write target". Bisects the YAML to the first failing line.
# CRuby: "ok <n lines>"
require "erb"
f = Dir[File.join(ENV.fetch("GEM_HOME"), "gems/rubocop-1.*/config/default.yml")].max
lines = File.readlines(f)
ok = lambda do |n|
  ERB.new(lines.first(n).join).result
  true
rescue SyntaxError
  false
rescue StandardError
  true
end
if ok.(lines.size)
  puts "ok #{lines.size > 0}"
else
  lo, hi = 0, lines.size
  while hi - lo > 1
    mid = (lo + hi) / 2
    ok.(mid) ? lo = mid : hi = mid
  end
  puts "first failing line #{hi}: #{lines[hi - 1].inspect}"
  # shrink from the front: largest start s with lines[s...hi] still failing
  okr = lambda do |s|
    ERB.new(lines[s...hi].join).result
    true
  rescue SyntaxError
    false
  rescue StandardError
    true
  end
  lo2, hi2 = 0, hi - 1
  while hi2 - lo2 > 1
    mid = (lo2 + hi2) / 2
    okr.(mid) ? hi2 = mid : lo2 = mid
  end
  puts "minimal failing range #{lo2 + 1}..#{hi}:", lines[lo2...hi].map(&:inspect).first(12)
end
