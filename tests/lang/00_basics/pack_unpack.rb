def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [[1, 2, 3].pack("C*"), [65, 66].pack("U*"), ["abc"].pack("a5"), ["abc"].pack("A5"), ["abc"].pack("Z*"), [1].pack("N"), [1].pack("v"), ["616263"].pack("H*")] }
t { [[1, -2].pack("s<l>").bytes, [2**40].pack("Q>").bytes, [-1].pack("q").bytes, [1.5].pack("e").bytes, [1.5].pack("G").bytes, [300].pack("w").bytes] }
t { ["ABC".unpack("C*"), "abc".unpack1("H*"), "\x00\x01".unpack("n"), "\xff\xff".unpack("s"), "\xff\xff\xff\xff".unpack1("l>"), "AB".unpack("a1a1"), "a b ".unpack("A*")] }
t { [["abc"].pack("m"), ["abc" * 30].pack("m").count("\n"), ["abc"].pack("m0"), "YWJj".unpack1("m"), ["hi"].pack("u"), ["hi"].pack("u").unpack1("u")] }
t { [["1011"].pack("B*").bytes, ["1011"].pack("b*").bytes, "\xA5".unpack("B*b*"), "\x12\x34".unpack("h*H*"), [1, 2].pack("CxC").bytes, "abcd".unpack("a1x2a1")] }
t { ["abc".unpack1("@1a2"), [1, 2, 3].pack("C2X1C").bytes, "\x01\x02\x03".unpack("C2@0C"), [97, 98].pack("U*").encoding.to_s, [97].pack("C").encoding.to_s] }
t { ["héllo".unpack("U*"), [104, 233].pack("U*"), "abc".unpack("C*") { }, "\x01\x00\x00\x00\x02\x00\x00\x00".unpack("V*"), [3.25].pack("d").unpack1("d")] }
t { [1].pack("Y") }
t { ["a"].pack("C") }
t { [].pack("C") }
