# cg32: TracePoint call/return events of a lazy-def stub's first call (the
# file is loaded while tracing, so every tier interprets it).
require "tmpdir"
dir = Dir.mktmpdir("cg32_stubt")
File.write(File.join(dir, "cg32_stubt_lib.rb"), "class CgT\n  def a(x) = b(x) + 1\n  def b(x) = x * 2\n  def unused = 0\nend\n")
calls = []
tp = TracePoint.new(:call, :return) { |t| calls << [t.event, t.method_id, t.event == :return ? t.return_value : nil] if t.defined_class.to_s == "CgT" }
tp.enable
require File.join(dir, "cg32_stubt_lib")
r = CgT.new.a(5)
tp.disable
p r, calls
p CgT.instance_method(:unused).arity, CgT.instance_method(:b).source_location[1]
