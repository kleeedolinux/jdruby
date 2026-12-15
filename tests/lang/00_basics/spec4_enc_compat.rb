# Encoding compatibility errors in string building.
a = "\xff".b
u = "é"
def try
  r = yield
  [r.encoding, r.bytesize]
rescue Encoding::CompatibilityError => e
  e.message
end
p try { "#{u}#{a}" }
p try { "x#{a}" }
p try { [u, a].join }
p try { u + a }
p try { "%s%s" % [u, a] }
p try { s = u.dup; s[0] = a; s }
p try { u.gsub("é", a) }
p try { u.index(a); "" }
p try { u.rstrip }
p try { "abc".force_encoding("UTF-16LE") + "a" }
p try { "#{"あ".encode("EUC-JP")}#{u}" }
