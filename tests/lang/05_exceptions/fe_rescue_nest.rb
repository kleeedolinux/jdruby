def a
  yield
rescue ArgumentError => e
  "rescued #{e.message}"
else
  "else"
ensure
  puts "ensure a"
end
p a { raise ArgumentError, "x" }
p a { 1 }
def retrying
  tries = 0
  begin
    tries += 1
    raise "fail" if tries < 3
    "ok after #{tries}"
  rescue
    retry
  end
end
p retrying
def nonlocal
  [1, 2, 3].each do |x|
    begin
      return x if x == 2
    ensure
      puts "ensure #{x}"
    end
  end
  :none
end
p nonlocal
def brk
  r = [1, 2].each do |x|
    begin
      break x * 7
    ensure
      puts "ens brk"
    end
  end
  r
end
p brk
def nxt
  [1, 2].map do |x|
    begin
      next x * 3
    ensure
      print "n"
    end
  end
end
p nxt
x = begin
  raise TypeError
rescue TypeError, NameError => e
  e.class
end
p x
def multi
  raise IOError, "io"
rescue ArgumentError
  :arg
rescue IOError, SystemCallError => e
  [:io, e.message]
end
p multi
def reraise
  begin
    raise "inner"
  rescue => e
    raise RuntimeError, "outer"
  end
rescue => e2
  [e2.message, e2.cause&.message]
end
p reraise
p (raise "z" rescue "modifier")
v = Integer("zz") rescue -1
p v
def ens_order
  out = []
  begin
    begin
      out << 1
      raise "e"
    ensure
      out << 2
    end
  rescue
    out << 3
  ensure
    out << 4
  end
  out
end
p ens_order
def ens_val
  return 1
ensure
  2
end
p ens_val
def ens_override
  return 1
ensure
  return 3
end
p ens_override
class MyErr < StandardError
  def initialize(msg = "custom default") = super
end
begin
  raise MyErr
rescue MyErr => e
  p e.message
end
begin
  raise MyErr.new("given")
rescue StandardError => e
  p [e.class, e.message]
end
p $!
begin
  raise "a"
rescue
  p $!.message
end
p $!
e = RuntimeError.new("boom")
begin; raise e; rescue => got; p got.equal?(e); end
def exc_in_ensure
  begin
    raise "first"
  ensure
    puts "in ensure: #{$!.message}"
  end
rescue => e
  e.message
end
p exc_in_ensure
r = [1, 2, 3].each_with_object([]) do |i, acc|
  begin
    raise "odd" if i.odd?
    acc << i
  rescue
    acc << -i
    next
  ensure
    acc << 0
  end
end
p r
begin
  [1].each { |q| raise StopIteration }
rescue StopIteration => e
  p e.class
end
p(begin; Integer("5"); rescue; 0; else; 99; end)
def wrap = yield
p wrap { begin; 1; ensure; 2; end }
x = 0
begin
  x += 1
  raise "again" if x < 2
rescue
  retry
ensure
  p [:ens, x]
end
