# ZeroDivisionError from the operator fast paths keeps the 'Integer#/' frame
def d(a, b) = a / b
def m(a, b) = a % b
def bd(a) = a / 0
[[1, 0], [10**30, 0], [-5, 0]].each do |a, b|
  begin; d(a, b); rescue ZeroDivisionError => e; puts e.backtrace.first(2).map { _1.sub(/\A.*?:/, "") }; end
  begin; m(a, b); rescue ZeroDivisionError => e; puts e.backtrace.first(2).map { _1.sub(/\A.*?:/, "") }; end
end
3.times { begin; bd(7); rescue ZeroDivisionError => e; p e.backtrace_locations.first.label; end }
begin; 1.div(0); rescue => e; p e.backtrace_locations.first.label; end
p d(7, 2), m(7, -2), d(10**30, 7)
