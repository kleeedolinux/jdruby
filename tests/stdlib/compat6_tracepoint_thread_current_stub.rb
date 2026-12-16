# An enabled TracePoint keeps working when user code redefines Thread.current
# (rspec-support's specs stub it; CRuby's TracePoint machinery calls no Ruby methods).
seen = []
tp = TracePoint.new(:raise) { |t| seen << t.raised_exception.message }
tp.enable
class << Thread
  alias_method :c6_orig_current, :current
  def current = raise("stubbed")
end
begin
  raise "traced"
rescue => e
  p e.message
end
class << Thread
  alias_method :current, :c6_orig_current
end
tp.disable
p seen
p Thread.current.equal?(Thread.main)
