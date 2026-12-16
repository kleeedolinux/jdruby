# yj2: a permanent :raise TracePoint must not change results; hot code still raises events
seen = []
tp = TracePoint.new(:raise) { |t| seen << t.raised_exception.message if seen.size < 5 }
tp.enable
def f(x) = x + 1
def g(x) = (x % 1000 == 0 ? raise("r#{x}") : x)
s = 0
30000.times { |i| s += f(i); begin; g(i); rescue => e; s += 1; end }
tp.disable
p s, seen
