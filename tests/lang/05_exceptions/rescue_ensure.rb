def risky(n)
  raise ArgumentError, "bad #{n}" if n == 1
  raise "runtime #{n}" if n == 2
  raise TypeError.new("type #{n}") if n == 3
  Integer("zz") if n == 4
  n
end
(0..4).each do |i|
  begin
    puts "ok #{risky(i)}"
  rescue ArgumentError, TypeError => e
    puts "#{e.class}: #{e.message}"
  rescue => e
    puts "other #{e.class}: #{e.message}"
  else
    puts "else #{i}"
  ensure
    puts "ensure #{i}"
  end
end
class MyErr < StandardError
  def initialize(msg = "my default") = super
end
begin
  raise MyErr
rescue MyErr => e
  p e.message, e.class.ancestors.take(3), e.is_a?(StandardError), e.full_message.class
end
begin
  raise MyErr, "custom"
rescue => e
  p e.message, e.inspect
end
tries = 0
begin
  tries += 1
  raise "fail" if tries < 3
  puts "succeeded after #{tries}"
rescue
  retry
end
def m_ensure
  return :from_body
ensure
  puts "in ensure"
end
p m_ensure
def m_rescue_mod = (raise "x" rescue :rescued)
p m_rescue_mod
x = Integer("42") rescue 0
y = Integer("no") rescue -1
p x, y
begin
  begin
    raise "inner"
  rescue => e
    raise RuntimeError, "outer from #{e.message}"
  end
rescue => e
  p e.message, e.cause&.message
end
def method_level
  raise IOError, "io"
rescue IOError => e
  "caught #{e.message}"
else
  "no error"
ensure
  puts "method ensure"
end
p method_level
e = RuntimeError.new("boom")
p e.message, e.backtrace, e.full_message rescue p $!
p [StandardError.new.message, RuntimeError.new.message, (raise rescue $!.class), ZeroDivisionError.ancestors.include?(StandardError)]
begin
  raise Exception, "base"
rescue StandardError
  puts "wrong"
rescue Exception => ex
  puts "Exception: #{ex.message}"
end
p $!
begin
  [1, 2].fetch(10)
rescue IndexError => e
  puts e.message
end
begin
  {a: 1}.fetch(:b)
rescue KeyError => e
  puts e.message, e.key.inspect, e.receiver.inspect
end
begin; :sym.unknown; rescue NoMethodError => e; p e.name, e.receiver, e.message; end
begin; raise StopIteration; rescue IndexError => e; p e.class; end
p((begin; 1; ensure; 2; end))
at_exit { puts "at_exit 1" }
at_exit { puts "at_exit 2" }
