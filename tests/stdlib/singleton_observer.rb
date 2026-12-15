require "singleton"
require "observer"
class Conf
  include Singleton
  attr_accessor :v
end
Conf.instance.v = 3
p Conf.instance.v, Conf.instance.equal?(Conf.instance)
begin
  Conf.new
rescue NoMethodError => e
  p e.message
end
class Ticker
  include Observable
  def tick(n)
    changed
    notify_observers(:tick, n)
  end
end
class Watcher
  def initialize(log) = @log = log
  def update(*a) = @log << a
end
log = []
t = Ticker.new
w = Watcher.new(log)
t.add_observer(w)
t.tick(1); t.tick(2)
p log, t.count_observers
t.delete_observer(w)
t.tick(3)
p log.size
