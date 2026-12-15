# "marshal data too short" in activesupport cache_coder_test (std7).
# Serializer#load does Marshal.load(dumped.delete_prefix!("SERIALIZED:")) on a String
# that the coder built by slicing a binary payload.
s = ("SERIALIZED:" + Marshal.dump([1, "x" * 300, {a: nil}])).b
p Marshal.load(s.dup.delete_prefix!("SERIALIZED:"))
big = "\x00\x11\x01\x00" + s
part = big.byteslice(4, big.bytesize - 4)
p Marshal.load(part.delete_prefix!("SERIALIZED:"))
part2 = big[4..]
p Marshal.load(part2.delete_prefix!("SERIALIZED:"))
dumped = s.dup
dumped.delete_prefix!("SERIALIZED:")
p dumped.bytesize == Marshal.dump([1, "x" * 300, {a: nil}]).bytesize
