# require "coverage" must give real line coverage (tiers 0/1). CRuby: [1, 1, nil, 1] / ok
require "coverage"
Coverage.start(lines: true)
require File.join(__dir__, "coverage_lines_lib.rb")
r = Coverage.result
p r.find { |k, _| k.end_with?("coverage_lines_lib.rb") }&.last&.dig(:lines)
puts "ok"
