# cg32: first use of a lazy-def stub from two fibers, several threads, a
# forked child and under GC pressure: one method, same results as CRuby.
require "tmpdir"
dir = Dir.mktmpdir("cg32_stubc")
src = +"class CgC\n"
40.times { |i| src << "  def m#{i}(x, y = #{i}) = x + y\n" }
src << "end\n"
File.write(File.join(dir, "cg32_stubc_lib.rb"), src)
require File.join(dir, "cg32_stubc_lib")

o = CgC.new
f1 = Fiber.new { a = o.m0(1); Fiber.yield a; o.m1(1) }
f2 = Fiber.new { b = CgC.instance_method(:m0).arity; Fiber.yield b; o.m0(2) }
p f1.resume, f2.resume, f1.resume, f2.resume
ths = 4.times.map { |t| Thread.new { (2..20).map { |i| o.public_send(:"m#{i}", t) }.sum } }
p ths.map(&:value)
rd, wr = IO.pipe
pid = fork do
  rd.close
  wr.write([o.m30(1), CgC.instance_method(:m31).parameters].inspect)
  wr.close
  exit!(0)
end
wr.close
p rd.read
Process.wait(pid)
p $?.success?
GC.stress = true
p o.m35(1), CgC.instance_method(:m36).arity
GC.stress = false
p (21..39).map { |i| CgC.instance_method(:"m#{i}").arity }.uniq, o.m39(1, 1)
