# al1: objects per call of ActiveSupport::BroadcastLogger-like dispatch and SimpleDelegator
require "delegate"
class L
  def info(msg = nil, &b) = (b ? b.call : msg)
  def debug?(*) = true
end
class BL
  def initialize(*ls) = (@broadcasts = ls)
  def info(...) = dispatch(:info, ...)
  def debug?(...) = dispatch(:debug?, ...)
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
def cnt(label)
  yield
  GC.disable
  a = GC.stat(:total_allocated_objects)
  1000.times { yield }
  b = GC.stat(:total_allocated_objects)
  GC.enable
  printf("%-28s %6.2f\n", label, (b - a) / 1000.0)
end
bl = BL.new(L.new)
bl2 = BL.new(L.new, L.new)
cnt("bl.info(msg)") { bl.info("x") }
cnt("bl.info { }") { bl.info { "y" } }
cnt("bl2.info(msg)") { bl2.info("x") }
cnt("bl.debug?") { bl.debug? }
d = SimpleDelegator.new([1, 2, 3])
cnt("delegator size") { d.size }
cnt("delegator first(1)") { d.first(1) }
cnt("delegator each {}") { d.each { } }
def m3(*a, **k, &b) = 1
args = [1]; kw = {}
cnt("send *a **k &b") { send(:m3, :x, *args, **kw, &nil) }
cnt("map 1") { [1].map { |x| x } }
