r = [1, 2, 3].map do |x|
  raise "bad" if x == 2
  x
rescue => e
  e.message
end
p r
l = lambda do
  raise ArgumentError
rescue ArgumentError
  :caught
ensure
  puts "lambda ensure"
end
p l.call
def m
  yield
rescue LocalJumpError => e
  [:lje, e.reason]
end
p m { 1 }
def meth_ensure_order
  log = []
  [1, 2].each do |i|
    log << i
  ensure
    log << :e
  end
  log
end
p meth_ensure_order
x = catch do |tag|
  10.times { |i| throw tag, i if i == 4 }
  :never
end
p x
begin
  throw :nope
rescue UncaughtThrowError => e
  p e.message, e.tag
end
def raise_in_ensure
  begin
    raise "one"
  ensure
    raise "two" rescue nil
  end
rescue => e
  e.message
end
p raise_in_ensure
begin
  raise TypeError, "msg", ["bt1"]
rescue => e
  p e.backtrace, e.message
end
class CustomError < StandardError
  def initialize(code) = (@code = code; super("code #{code}"))
  attr_reader :code
end
begin
  raise CustomError.new(42)
rescue CustomError => e
  p e.code, e.message, e.full_message(highlight: false).lines.first.include?("code 42")
end
e = (raise "x" rescue $!)
p e.class, e.message
p (Integer("q") rescue "fallback")
def exc_retval
  raise "boom"
rescue
  :from_rescue
else
  :from_else
ensure
  :ignored
end
p exc_retval
begin
  raise Exception, "base"
rescue StandardError
  p :wrong
rescue Exception => e
  p [:right, e.message]
end
begin
  [1].fetch(5)
rescue IndexError => e
  p e.message
end
begin
  {}.fetch(:k)
rescue KeyError => e
  p e.message, e.key, e.receiver
end
begin
  nil.upcase
rescue NoMethodError => e
  p e.message, e.name, e.receiver
end
begin
  raise "with cause"
rescue => e1
  begin
    raise ArgumentError, "second"
  rescue => e2
    p e2.cause.message
  end
end
def ensure_return_value
  [1, 2].each do |v|
    begin
      return v
    ensure
      puts "cleanup #{v}"
    end
  end
end
p ensure_return_value
p((begin; 1; rescue; 2; end))
err = RuntimeError.new("re")
p err.message, err.backtrace, (raise err rescue $!.backtrace.is_a?(Array))
z = begin
  Integer("1")
rescue
  0
else
  :else_val
end
p z
