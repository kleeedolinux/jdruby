# Character reads of an IO with an internal encoding transcode (read without length, gets,
# readlines); IO.read offset rules; Ruby 4.0: "|cmd" is a plain path for IO.read & co.
require "tmpdir"
Dir.mktmpdir("c6tr") do |d|
  path = File.join(d, "f")
  File.binwrite(path, "caf\xE9\nna\xEFve\n")
  File.open(path, "r:iso-8859-1:utf-8") do |f|
    s = f.read
    p [s, s.encoding]
  end
  File.open(path, internal_encoding: "utf-8", external_encoding: "iso-8859-1") do |f|
    l = f.gets
    p [l, l.encoding]
    p f.readlines.map { |x| [x, x.encoding] }
  end
  File.open(path, "r:iso-8859-1:utf-8") do |f|
    b = "x".encode("utf-16le")
    f.read(nil, b)
    p [b, b.encoding]
  end
  File.open(path, "r:iso-8859-1:utf-8") do |f|
    p f.read(3).encoding
  end
  p IO.read(path, 3, nil)
  begin
    IO.read(path, 3, -1)
  rescue ArgumentError => e
    p e.message
  end
  Dir.chdir(d) do
    begin
      IO.read("|echo hi")
    rescue SystemCallError => e
      p e.class
    end
    begin
      IO.readlines("|echo hi")
    rescue SystemCallError => e
      p e.class
    end
  end
end
