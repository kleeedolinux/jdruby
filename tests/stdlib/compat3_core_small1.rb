# small core behaviours from ruby/spec (pack nil/empty, Hash#slice identity, grep_v $~, enum sizes, quote encoding)
p [nil].pack("B"), [nil].pack("b"), [""].pack("B"), [""].pack("B3"), ["1"].pack("B3")
p [].pack("").encoding, [1].pack("C").encoding
h = {}.compare_by_identity
h["a"] = 1
p h.slice("a").compare_by_identity?
"z" =~ /z/
p %w[a e].grep_v(/e/)
p $~[0]
p [1, :a, "match"].grep_v(/a/) { $~ && $~[0] }
p [1, 2, 3].combination(-1).size, [1, 2, 3].combination(2).size, [1, 2, 3].combination(4).size
p [1, 2].repeated_permutation(2).size, [1, 2].repeated_combination(3).size
p Regexp.quote("abc".encode("EUC-JP")).encoding, Regexp.escape("a.b".b).encoding
p Regexp.union("a".encode("EUC-JP"), "b".encode("EUC-JP")).encoding
