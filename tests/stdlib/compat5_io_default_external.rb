# reads from an IO without an external encoding use Encoding.default_external (at read time)
require 'tempfile'
path = "/tmp/compat5_io_defext_#{$$}.txt"
File.write(path, "ab\ncd\n")
begin
  f = File.open(path)
  p f.gets.encoding
  Encoding.default_external = 'ASCII-8BIT'
  p f.gets.encoding, f.external_encoding
  f.close
  p File.read(path).encoding
  p File.open(path) { |g| [g.read.encoding, g.external_encoding] }
  p IO.readlines(path).map(&:encoding).uniq
  Tempfile.open("c5") do |t|
    t.write("\x82ab")
    t.rewind
    p t.read.encoding, t.external_encoding
  end
  Encoding.default_external = 'ISO-8859-1'
  p File.read(path).encoding
  p File.open(path, "rb") { |g| g.read.encoding }
  p File.open(path, "r:UTF-8") { |g| g.read.encoding }
ensure
  Encoding.default_external = 'UTF-8'
  File.unlink(path)
end
