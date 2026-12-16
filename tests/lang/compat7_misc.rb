# compat7: assorted compatibility checks (output must equal CRuby 4.0)
$stderr = $stdout
module C7M; X = 1; end
C7M.const_set(:X, 2)
p C7M::X
p "a-b".match("-")
p "a-b".match("-").inspect
p(/(?<x>b)/.match("ab"))
t = Time.at(1_700_000_000, 123_456_789, :nsec)
t2 = Marshal.load(Marshal.dump(t))
p [t2.nsec, t2 == t, t2.subsec]
p Marshal.load(Marshal.dump(Time.utc(2000, 1, 2, 3, 4, 5.5r))).utc?
p Kernel.eval("self").equal?(Kernel)
p eval("self").equal?(self)
x = 5
p Kernel.eval("x") rescue p $!.class
