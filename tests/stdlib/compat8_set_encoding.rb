# IO#set_encoding argument checks (CRuby 4.0.9)
fn = "/tmp/compat8_se_#{Process.pid}.txt"
File.write(fn, "abc")
io = File.new(fn, "w:utf-8")
io.binmode
[{ newline: :lf }, { universal_newline: true }, { crlf_newline: true }].each do |kw|
  begin
    io.set_encoding("utf-8", **kw)
    p :no_error
  rescue ArgumentError => e
    p e.message
  end
end
io.close
io = File.new(fn, "w:utf-8")
begin
  io.set_encoding("utf-8", newline: :invalid)
rescue ArgumentError => e
  p e.message
end
begin
  io.set_encoding("utf-8", newline: "invalid")
rescue ArgumentError => e
  p e.message
end
p((io.set_encoding(nil, "UTF-8") rescue $!.class))
io.close
io = File.new(fn, "r")
begin
  io.set_encoding("utf-16be")
rescue ArgumentError => e
  p e.message
end
io.set_encoding(Encoding::UTF_16BE, Encoding::UTF_16LE)
p io.external_encoding, io.internal_encoding
de = Encoding.default_external
Encoding.default_external = Encoding::UTF_16BE
begin
  io.set_encoding(nil)
  p io.external_encoding
rescue ArgumentError => e
  p e.message
ensure
  Encoding.default_external = de
end
io.close
io = File.new(fn, "w")
io.set_encoding(Encoding::UTF_16BE)
p io.external_encoding
io.set_encoding("UTF-8", "-")
p io.internal_encoding
io.close
File.delete(fn)
