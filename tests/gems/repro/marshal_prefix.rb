# activesupport cache_coder_test: "SERIALIZED:" + Marshal.dump(x), later
# Marshal.load(s.delete_prefix!("SERIALIZED:")) -> jdruby "marshal data too short".
# CRuby: [Encoding::BINARY, true, "SERIALIZED:".size] then [1, "é", :s]
d = "SERIALIZED:" + Marshal.dump([1, "é", :s])
p [d.encoding, d.start_with?("SERIALIZED:"), 11]
s = d.dup
r = s.delete_prefix!("SERIALIZED:")
p Marshal.load(r)
