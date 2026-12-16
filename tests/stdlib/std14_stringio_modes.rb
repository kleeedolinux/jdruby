# StringIO.new mode handling: Integer modes, keywords, frozen strings, truncation, encodings
require "stringio"
def t
  yield
rescue => e
  "#{e.class}: #{e.message}"
end
s = +"example"
io = StringIO.new(s, IO::RDWR | IO::TRUNC)
p [s, io.closed_read?, io.closed_write?]
io = StringIO.new(+"abc", IO::WRONLY | IO::APPEND); io.write("d"); p io.string
p t { StringIO.new("frozen".freeze, "w") }
p t { StringIO.new("frozen".freeze, IO::RDONLY | IO::TRUNC) }
p StringIO.new("frozen".freeze).closed_write?
io = StringIO.new(+"x", mode: "a"); io.write("y"); p io.string
p StringIO.new(+"x", binmode: true).external_encoding
p StringIO.new(+"x", "r:ISO-8859-1").external_encoding
p t { StringIO.new(+"x", "r:UTF-8", encoding: "UTF-8") }
p t { StringIO.new(+"x", "rb", binmode: true) }
p t { StringIO.new(+"x", "rt", binmode: true) }
p t { StringIO.new(+"x", binmode: true, textmode: true) }
p t { StringIO.new(+"x", "r", mode: "r") }
m = Object.new; def m.to_str = "r"
p StringIO.new(+"abc", m).closed_write?
p StringIO.new.string.encoding
w = StringIO.new(+"", "wb"); w << "\xff".b; p [w.string.bytes, w.string.encoding]
p StringIO.new(+"x", "rb").external_encoding
p StringIO.new(+"x", "rb", encoding: "UTF-8").external_encoding rescue p $!.class
p StringIO.new(+"x", binmode: true, encoding: "ISO-8859-1").external_encoding
p StringIO.new(+"x", encoding: "ISO-8859-1").external_encoding
p StringIO.new(+"x", "r:EUC-JP").string.encoding
