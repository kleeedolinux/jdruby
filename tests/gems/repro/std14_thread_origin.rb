# debug preload (-r): Thread#inspect shows where the thread was created and its alive?/status
class Thread
  class << self
    alias_method :__std14_new, :new
    def new(*a, **k, &b)
      t = __std14_new(*a, **k, &b)
      t.instance_variable_set(:@__std14_origin, caller(1, 6))
      t
    end
  end
  def to_s = inspect
  def inspect
    "#<Thread #{object_id} main=#{equal?(Thread.main)} cur=#{equal?(Thread.current)} alive=#{alive?} st=#{status.inspect} from=#{(@__std14_origin || []).join(' | ')}#{equal?(Thread.current) ? '' : ' CURRENT=' + Thread.current.inspect}>"
  end
end
