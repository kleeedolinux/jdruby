# gsub/sub result takes the encoding of a replacement covering the whole string (mail value_decode)
u16 = "\x30\x42".dup.force_encoding("UTF-16")
r = "=?a?=".gsub(/=\?a\?=/) { u16 }
p r.encoding, r.bytes
r = "=?a?=".sub(/.+/) { u16 }
p r.encoding
jis = "\e$B$$\e(B".dup.force_encoding("ISO-2022-JP")
r = begin; "X =?j?=".gsub(/=?j?=/) { jis }; rescue => e; e.class; end
p r
l1 = "\xE4".dup.force_encoding("ISO-8859-1")
r = "a b".gsub(/b/) { l1 }
p r.encoding
r = "a b".gsub(/b/) { "é" }
p r.encoding
r = begin; "ab".b.gsub(/b/) { "é" }; rescue => e; e.class; end
p r.is_a?(String) ? r.encoding : r
