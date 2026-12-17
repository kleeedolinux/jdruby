# String: selector ranges, to_f forms, chomp on UTF-32, scrub! on frozen (CRuby 4.0.9)
%w[squeeze count delete].each do |m|
  begin
    "hello".send(m, "z-a")
  rescue ArgumentError => e
    p [m, e.message]
  end
end
p((+"hello").squeeze!("a-z"), "hello".rstrip("lo"), (("hello".rstrip("z-a")) rescue $!.class))
p "1.".to_f, "+1.".to_f, "-1.".to_f, "1.e+0".to_f, "1.e-2".to_f, "1.5e3".to_f, ".5".to_f, "1._5".to_f, "1e".to_f
p(("1.0".encode("UTF-16LE").to_f rescue [$!.class, $!.message]))
p(("1.0".force_encoding("UTF-16").to_f rescue [$!.class, $!.message]))
s = "abc\r\n".encode("utf-32be")
p s.chomp == "abc".encode("utf-32be"), (+s).chomp!.bytesize, "ab\r".encode("UTF-16LE").chomp.bytesize, "ab".encode("UTF-16BE").chomp.bytesize
x = "a".freeze
p x.scrub!, x.frozen?
p (-"abcあ\x81".dup.force_encoding("utf-8")).scrub("*")
begin
  "ab\xff".dup.force_encoding("utf-8").freeze.scrub!
rescue FrozenError => e
  p e.class
end
