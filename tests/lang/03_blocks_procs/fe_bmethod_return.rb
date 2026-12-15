class A
  define_method(:m) { |x| return x * 2 if x > 1; :small }
  define_method(:each_ret) { [1, 2, 3].each { |v| return v * 10 if v == 2 }; :none }
  define_method(:nxt) { next 5; 6 }
  pr = proc { |a| return a + 1 }
  define_method(:from_proc, &pr)
  l = lambda { |a| return a + 2 }
  define_method(:from_lambda, &l)
  define_method(:ens) do
    begin
      return :body
    ensure
      puts "ensure ran"
    end
  end
end
a = A.new
p a.m(5), a.m(0), a.each_ret, a.nxt, a.from_proc(1), a.from_lambda(1), a.ens

l = ->(x) { [1, 2].each { |y| return x + y }; :no }
p l.call(10)
def outer
  l = lambda { return 1 }
  l.call
  2
end
p outer
def viaproc
  [1, 2, 3].each { |x| return x if x == 2 }
  :none
end
p viaproc
o = Object.new
o.define_singleton_method(:s) { |x| return x.to_s }
p o.s(4)
