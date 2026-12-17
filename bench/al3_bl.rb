# al3: objects per call of the BroadcastLogger dispatch pattern (activesupport broadcast_logger.rb)
class L
  def info(*a, **k, &b) = (b ? b.call : a.first)
  def debug(m = nil, &b) = m
  def respond_to?(*) = true
end
class BL
  def initialize = (@broadcasts = [L.new])
  %w[info debug].each do |m|
    class_eval <<-RUBY, __FILE__, __LINE__ + 1
      def #{m}(...)
        dispatch(:#{m}, ...)
      end
    RUBY
  end
  private
  def dispatch(method, *args, **kwargs, &block)
    if block_given?
      called, result = false, nil
      block = proc { |*args, **kwargs|
        if called then result
        else
          called = true
          result = yield(*args, **kwargs)
        end
      }
    end
    @broadcasts.map { |logger|
      logger.send(method, *args, **kwargs, &block)
    }.first
  end
end
def fwd3(*a, **k, &b) = tgt(*a, **k, &b)
def tgt(*a, **k) = a
def fwdd(...) = tgt(...)
def mapfirst(a) = a.map { |x| x }.first
def blk_given(&b) = b
def mkproc = proc { |*a, **k| 1 }
def yld_splat(*a, **k) = yield(*a, **k)

def cnt(n = 2000)
  yield; yield
  a = GC.stat(:total_allocated_objects)
  n.times { yield }
  ((GC.stat(:total_allocated_objects) - a).to_f / n).round(2)
end
bl = BL.new
s = "msg"
one = [1]
rows = {
  "baseline" => -> { nil },
  "bl.info(s)" => -> { bl.info(s) },
  "bl.info { s }" => -> { bl.info { s } },
  "bl.debug(s)" => -> { bl.debug(s) },
  "fwd3(1)" => -> { fwd3(1) },
  "fwd(...)(1)" => -> { fwdd(1) },
  "[x].map{}.first" => -> { mapfirst(one) },
  "proc{|*a,**k|}" => -> { mkproc },
  "yield(*a,**k)" => -> { yld_splat(1) { |x| x } },
  "send(:m,*a,**k)" => -> { a = [s]; k = {}; tgt(*a, **k) },
}
if (r = ENV["AL3_ROW"])
  f = rows.fetch(r); 100_000.times { f.() }
else
  rows.each { |k, f| puts format("%-20s %6.2f", k, cnt(&f)) }
end
