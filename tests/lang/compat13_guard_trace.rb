# A guard updates the source position of its call. The line event belongs
# to the selected body even when it starts on the very same line.
def c13_traced_case(src, v)
  events = []
  trace = TracePoint.new(:line) { |tp| events << tp.lineno if tp.path == "guard_case.rb" }
  result = trace.enable { eval(src, binding, "guard_case.rb", 1) }
  p [result, events]
end

src = <<'RUBY'
case v
in [Integer => a, *] if a > 0 then a
in {k:} then k
else nil
end
RUBY
c13_traced_case(src, [3])
c13_traced_case(src, [-1])
c13_traced_case(src, {k: 4})

src = <<'RUBY'
case v
in [Integer => a, *] if a > 0
  a
else
  nil
end
RUBY
c13_traced_case(src, [3])
c13_traced_case(src, [-1])
c13_traced_case("v\n  .abs\n  .to_s", -1)

matcher = Class.new do
  private
  def ===(other)
    other == :test
  end
end.new
p (case :test; when matcher; true; else false; end)
p (case :test; in ^matcher; true; else false; end)
