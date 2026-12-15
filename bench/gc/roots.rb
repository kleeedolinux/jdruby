# Root-table size vs pause: load rubygems, define CLASSES classes with
# methods, constants and class ivars, then allocate steadily.
#   CLASSES=5000 JDRUBY_GC_STATS=1 jdruby bench/gc/roots.rb
require "rubygems"
N = (ENV["CLASSES"] || "5000").to_i
i = 0
while i < N
  k = Class.new
  k.class_eval("def m0; #{i}; end; def m1; :a; end; def m2(x) x + 1; end")
  k.instance_variable_set(:@tag, "k#{i}")
  Object.const_set("RootsK#{i}", k)
  i += 1
end
syms = (0...N).map { |j| :"sym_#{j}" }
t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
worst = 0.0
last = t0
acc = 0
200_000.times do |j|
  a = [j, "x#{j}"]
  acc += a[1].size
  if j % 100 == 0
    t = Process.clock_gettime(Process::CLOCK_MONOTONIC)
    worst = t - last if t - last > worst
    last = t
  end
end
printf("classes=%d syms=%d acc=%d worst_100_iters_ms=%.3f\n", N, syms.size, acc, worst * 1000)
