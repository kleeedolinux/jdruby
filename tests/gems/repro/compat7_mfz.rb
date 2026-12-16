def t1 = Marshal.load(Marshal.dump("foo"), freeze: true).frozen?
def t2 = Marshal.load(Marshal.dump("foo"), :freeze.to_proc).frozen?
p t1, t2
p [1].map { Marshal.load(Marshal.dump("foo"), freeze: true).frozen? }
p Marshal.load(Marshal.dump("foo"), :freeze.to_proc).frozen?
p Marshal.load(Marshal.dump("foo"), proc { |o| o.freeze }).frozen?
x = Marshal.load(Marshal.dump("foo"), freeze: true)
p x.frozen?
