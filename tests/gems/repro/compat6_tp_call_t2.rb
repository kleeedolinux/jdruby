calls = []
tp = TracePoint.new(:call) { |t| calls << t.method_id }
def traced = :ok
tp.enable
traced
tp.disable
p calls
