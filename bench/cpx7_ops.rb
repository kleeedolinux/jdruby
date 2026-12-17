# cpx7: one operation in a loop: ruby bench/cpx7_ops.rb <dup|sdup|interp|match|sub> <n>
op = ARGV[0]; n = ARGV[1].to_i
class Pt; def initialize; @a = 1; @b = 2; end; end
o = Pt.new; s = "hello world " * 2; a = "abc"; b = "def"; re = /wor/
i = 0
case op
when "dup" then while i < n; o.dup; i += 1; end
when "sdup" then while i < n; s.dup; i += 1; end
when "interp" then while i < n; "#{a}/#{b}"; i += 1; end
when "match" then while i < n; s.match?(re); i += 1; end
when "sub" then while i < n; s.sub(re, "x"); i += 1; end
end
