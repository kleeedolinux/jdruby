require "encs"
["abc", "abc".b, "abc".encode("US-ASCII"), "abc".encode("EUC-JP"), "abc".encode("Shift_JIS"),
 "abc".encode("ISO-8859-1"), "abc".encode("UTF-16LE"), "abc".encode("Windows-1252")].each do |s|
  p Encs.info(s)
end
p Encs.find("EUC-JP"), Encs.find("iso-8859-15"), Encs.find("UTF-8"), Encs.find("no-such")
s = Encs.make("\xA4\xA2".b, "EUC-JP")
p s.encoding, s.valid_encoding?, s.encode("UTF-8")
t = Encs.assoc("\x82\xA0".b, Encoding::Shift_JIS)
p t.encoding, t.encode("UTF-8")
