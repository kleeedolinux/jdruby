# $! is restored when a rescue/ensure finishes, also across methods and blocks
class E1 < StandardError; end
def fail_inside
  raise E1, "one"
rescue E1
  :rescued
end
def bare_raise
  raise
rescue => e
  [e.class, e.message]
end
p fail_inside, $!
p bare_raise
def via_catch
  catch(:t) do
    begin
      raise E1, "two"
    rescue E1
      throw :t
    end
  end
  $!
end
p via_catch
def via_break
  [1].each do
    begin
      raise E1, "three"
    rescue E1
      break
    end
  end
  $!
end
p via_break
def via_return
  begin
    raise E1, "four"
  rescue E1
    return $!.message
  end
end
p via_return, $!
def via_next
  [1, 2].map do |x|
    begin
      raise E1, "n#{x}"
    rescue E1
      next $!.message
    end
  end
end
p via_next, $!
def ensure_path
  begin
    raise E1, "five"
  rescue E1
    begin
      yield
    ensure
      :e
    end
  end
end
ensure_path { }
p $!
r = [1].each { |x| begin; raise E1; rescue; break $!.class; end }
p r, $!
p bare_raise
# $! is per thread / fiber: a new one starts with nil, switches do not leak it
Thread.report_on_exception = false
(Thread.new { raise ThreadError }.join rescue p :joined)
p Thread.new { $! }.value
begin
  raise IOError
rescue
  p Thread.new { $! }.value, Fiber.new { $! }.resume, $!
  q = Queue.new
  t = Thread.new { q.pop; $! }
  q << 1
  p t.value, $!
end
t2 = Thread.new { begin; raise KeyError; rescue; Thread.pass; sleep 0.05; $!; end }
sleep 0.01
p $!, t2.value
