# al1: allocation sites of SimpleDelegator#method_missing / BroadcastLogger dispatch (JDRUBY_ALLOC_STATS=1)
require "delegate"
class L
  def info(msg = nil, &b) = (b ? b.call : msg)
end
class BL
  def initialize(*ls) = (@broadcasts = ls)
  def info(...) = dispatch(:info, ...)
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
bl = BL.new(L.new)
if ARGV[0] == "blk"
  100_000.times { bl.info { "y" } }
else
  100_000.times { bl.info("x") }
end
