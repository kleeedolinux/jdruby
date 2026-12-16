# cg25: :line TracePoint events of a method that already ran hot (compiled in tiers 1/2).
def work(x)
  y = x + 1
  z = y * 2
  z - 3
end

def loopy(n)
  s = 0
  i = 0
  while i < n
    s += i
    i += 1
  end
  s
end

50_000.times { |k| work(k) }
3.times { loopy(30_000) }

lines = []
tp = TracePoint.new(:line) { |t| lines << t.lineno if t.path == __FILE__ }
tp.enable
r = work(5)
q = loopy(2)
tp.disable
p r, q
p lines

calls = []
tp2 = TracePoint.new(:call, :return) { |t| calls << [t.event, t.method_id, t.lineno] if t.path == __FILE__ }
tp2.enable { work(1) }
p calls
