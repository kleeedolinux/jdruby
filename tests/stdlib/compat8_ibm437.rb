# IBM437 transcoding both ways (CRuby has the table)
all = (0..255).map(&:chr).join.force_encoding("IBM437")
u = all.encode("UTF-8")
p u.codepoints.last(130)
p u.encode("IBM437").bytes == all.bytes
p "ƒ".encode("IBM437").bytes
begin
  "€".encode("IBM437")
rescue => e
  p e.class, e.message
end
p "a€b".encode("IBM437", undef: :replace).bytes
p "é".encode("CP437").bytes
