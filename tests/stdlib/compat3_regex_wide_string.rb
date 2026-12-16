# an ASCII regexp against a UTF-16 or UTF-32 string raises CompatibilityError (faraday escape)
def t
  yield
rescue Exception => e
  [e.class, e.message]
end
s = "a b".encode("UTF-16LE")
p t { s.gsub(/([^a-zA-Z0-9_.~-]+)/) { "x" } }
p t { s =~ /a/ }, t { s.match?(/a/) }, t { s.scan(/./) }
p t { "ab".encode("UTF-32BE").sub(/b/, "c") }
p t { "a\xFF".b.gsub(//, "-") }, t { "\xE3\x81".force_encoding("UTF-8").gsub(//, "-") }
