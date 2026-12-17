# al3: objects per forwarding shape (GC.stat delta per call); AL3_ROW=<name>: loop only that row
class T
  def m(a = nil, &b) = a
  def r(*a) = a
  def s1(meth, *args, **kwargs, &block) = send(meth, *args, **kwargs, &block)
  def s2(meth, *args, **kwargs, &block) = m(*args, **kwargs, &block)
  def s3(meth, *args, &block) = __send__(meth, *args, &block)
  def s4(meth, *args) = send(meth, *args)
  def s5(*args) = m(*args)
  def s6(meth, *args) = r(meth, *args)
  def f1(...) = m(...)
  def f2(...) = s4(:m, ...)
  def f3(...) = s1(:m, ...)
end
def cnt(n = 2000)
  yield; yield
  a = GC.stat(:total_allocated_objects)
  n.times { yield }
  ((GC.stat(:total_allocated_objects) - a).to_f / n).round(2)
end
t = T.new
rows = {
  "send(m,*a,**k,&b)" => -> { t.s1(:m, 1) },
  "m(*a,**k,&b)" => -> { t.s2(:m, 1) },
  "__send__(m,*a,&b)" => -> { t.s3(:m, 1) },
  "send(m,*a)" => -> { t.s4(:m, 1) },
  "m(*a)" => -> { t.s5(1) },
  "r(x,*a)" => -> { t.s6(:m, 1) },
  "f(...)->m(...)" => -> { t.f1(1) },
  "f(...)->s4(:m,...)" => -> { t.f2(1) },
  "f(...)->s1(:m,...)" => -> { t.f3(1) },
}
if (r = ENV["AL3_ROW"])
  f = rows.fetch(r); 100_000.times { f.() }
else
  rows.each { |k, f| puts format("%-22s %6.2f", k, cnt(&f)) }
end
