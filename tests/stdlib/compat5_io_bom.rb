# "BOM|enc" in mode strings and in the encoding keyword (csv passes bom|utf-8 there)
path = "/tmp/compat5_io_bom_#{$$}.txt"
begin
  File.binwrite(path, "\xEF\xBB\xBFabc\n")
  p File.open(path, "r:bom|utf-8", &:read)
  p File.open(path, "r:BOM|UTF-8") { |f| [f.read, f.external_encoding] }
  p File.open(path, encoding: "bom|utf-8") { |f| [f.read, f.external_encoding] }
  p File.open(path, "r", encoding: "BoM|utf-8") { |f| f.read }
  p File.read(path, mode: "rb:BOM|UTF-8")
  p File.open(path, "r:utf-8", &:read).bytesize
  File.binwrite(path, "\xFF\xFEa\x00".b)
  p File.open(path, "rb:BOM|UTF-8") { |f| [f.external_encoding, f.read.bytes] }
  File.binwrite(path, "plain")
  p File.open(path, "r:BOM|UTF-8") { |f| [f.external_encoding, f.read] }
  p File.open(path, encoding: "utf-8:utf-16le") { |f| f.internal_encoding }
  require 'csv'
  File.binwrite(path, "\xEF\xBB\xBFa,b\n1,2\n")
  p CSV.read(path, encoding: "bom|utf-8")
ensure
  File.unlink(path) rescue nil
end
