# spec5 fixes round 11 (compare with the reference)
p((1..5).overlap?(5..6), (1...5).overlap?(5..6), (nil..3).overlap?(nil..1), (1..2).overlap?(3..4))
begin; (1..2).overlap?(3); rescue TypeError => e; p e.message; end
p 2**64 <=> (2**64).to_f, (2**64 + 1) <=> (2**64).to_f, 3 <=> Object.new, 1 <=> Float::NAN
o = Object.new
def o.coerce(x) = [x, 22]
p 5 <=> o
p 0x80.chr.encoding, 65.chr.encoding, 0x3042.chr("UTF-8"), 0x8140.chr("Shift_JIS").bytes
begin; 256.chr; rescue RangeError => e; p e.message; end
begin; (2**70).chr; rescue RangeError => e; p e.message; end
begin; 0xD800.chr("UTF-8"); rescue RangeError => e; p e.message; end
begin; 0x80.chr("US-ASCII"); rescue RangeError => e; p e.message; end
p "x".encoding # unicode_normalize is not here: tier 2 compiles its tables in 13 s
s = +""; p s.succ!
begin; "abc".rjust; rescue ArgumentError => e; p e.message; end
p eval("__FILE__")
