require "racc/parser"
require_relative "calc_parser"

p Racc::Parser::Racc_Runtime_Core_Version_C rescue p $!
p Racc::Parser::Racc_Main_Parsing_Routine
c = Calc.new
["1 + 2 * 3", "(1 + 2) * 3", "-4 * 2 - 10 / 5", "2 * (3 + (4 - 1)) * 5", ""].each do |e|
  p [e, c.parse(e)]
end
begin
  c.parse("1 + * 2")
rescue Racc::ParseError => e
  p e.class
end
p (1..300).map { |i| c.parse("#{i} * 2 + #{i}") }.sum
