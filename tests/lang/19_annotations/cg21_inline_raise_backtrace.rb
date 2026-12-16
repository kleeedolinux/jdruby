# jdruby: typed
# cg21: a `raise` inside a callee the HIR inliner inlines (small method,
# `raise X, msg` with arguments; a `#:` signature check) must give the
# same backtrace as an out-of-line call: file, line and method label of
# every frame, as on CRuby. Run in tiers 0/1/2 (hot loop, so the callers
# get compiled and the callees inlined).
begin
  require "jdruby/annotations"
rescue LoadError
  $LOAD_PATH.unshift(File.expand_path("../../../shim/jdruby-annotations/lib", __dir__))
  require "jdruby/annotations"
end

class Calc
  def initialize(k)
    @k = k
  end

  def step(i)
    raise ArgumentError, "bad #{i}" if i == 4999
    i * @k
  end

  #: (Integer) -> Integer
  def typed(i) = i + @k

  def guard(i)
    raise "plain #{i}" if i > 4998
    i
  end
end

def show(e)
  puts "#{e.class}: #{e.message}"
  e.backtrace_locations.first(3).each do |l|
    puts "  #{File.basename(l.path)}:#{l.lineno}:in #{l.label}"
  end
end

def run_step(c)
  s = 0
  i = 0
  while i < 5000
    s += c.step(i)
    i += 1
  end
  s
end

def run_typed(c)
  s = 0
  i = 0
  while i < 5000
    s += c.typed(i == 4999 ? "x" : i)
    i += 1
  end
  s
end

def run_guard(c)
  s = 0
  i = 0
  while i < 5000
    s += c.guard(i)
    i += 1
  end
  s
end

c = Calc.new(2)
3.times do
  begin
    run_step(c)
  rescue ArgumentError => e
    show(e)
  end
  begin
    run_typed(c)
  rescue TypeError, NoMethodError => e
    puts e.class
    l = e.backtrace_locations.find { |x| x.label.include?("run_typed") }
    puts "  caller #{File.basename(l.path)}:#{l.lineno}:in #{l.label}" if l
  end
  begin
    run_guard(c)
  rescue RuntimeError => e
    show(e)
  end
end
