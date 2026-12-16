# compat7: Marshal.dump of encoded/binary Symbols, non-dumpable thread primitives.
p Marshal.dump("\xE2\x86\x92".b.to_sym)
p Marshal.dump("\xFE\xFF!\x92".force_encoding("UTF-16").to_sym) rescue p $!
p Marshal.dump(:"→")
p Marshal.dump([:"→", :"→", "x"])
s = "\xA4\xA2".force_encoding("EUC-JP").to_sym
d = Marshal.dump([s, s, "y"])
p d
r = Marshal.load(d)
p r[0] == s, r[0].encoding, r[2]
[Mutex.new, Queue.new, SizedQueue.new(1), ConditionVariable.new].each do |o|
  Marshal.dump(o)
rescue TypeError => e
  p e.message
end
