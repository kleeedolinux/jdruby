# cg18: threads, fibers and fork around baseline-compiled methods and
# run-once bodies (class bodies / evals whose decoded ops are freed when they
# return): fibers suspended inside hot methods, class bodies evaluated by
# several threads at once, a fork from a thread while others run.
class Gen
  def initialize(n) = @n = n
  def step(i)
    v = i * @n
    Fiber.yield(v) if i % 7 == 0
    v + 1
  end
  def run(k) = (0...k).sum { |i| step(i) }
  def flat(k) = (0...k).sum { |i| i * @n + 1 }
end

fibers = 4.times.map { |n| Fiber.new { Gen.new(n + 1).run(60) } }
ys = []
fibers.each { |f| while f.alive?; r = f.resume; ys << r; end }
p ys.sum

e = Enumerator.new { |y| 100.times { |i| y << Gen.new(2).flat(i % 9) } }
acc = 0
50.times { acc += e.next }
p acc

q = Queue.new
th = 6.times.map do |t|
  Thread.new do
    s = 0
    20.times do |j|
      eval("class K#{t}_#{j}; def v(x) = x * #{j + 1} + #{t}; end")
      k = Object.const_get(:"K#{t}_#{j}").new
      40.times { |i| s += k.v(i) }
    end
    q << s
  end
end
r = th.map { q.pop }.sum
th.each(&:join)
p r

pids = []
w = Thread.new do
  rd, wr = IO.pipe
  pid = fork do
    rd.close
    s = 0
    5.times { |j| eval("class F#{j}; def g(x) = x + #{j}; end"); 50.times { |i| s += Object.const_get(:"F#{j}").new.g(i) } }
    wr.write(s.to_s)
    wr.close
    exit!(0)
  end
  wr.close
  out = rd.read
  Process.wait(pid)
  out.to_i
end
busy = Thread.new { s = 0; 3000.times { |i| s += Gen.new(1).step(i * 7 + 1) }; s }
p [w.value, busy.value]
