# compat7: IO#write transcodes into the IO's external encoding.
require "tmpdir"
Dir.mktmpdir do |d|
  f = File.join(d, "x")
  File.open(f, "w", encoding: "UTF-16LE") { |io| io.write("abé") }
  p File.binread(f).bytes
  File.open(f, "w:ISO-8859-1") { |io| io.print("café"); io.puts("!") }
  p File.binread(f).bytes
  File.open(f, "wb") { |io| io.write("é") }
  p File.binread(f).bytes
  begin
    File.open(f, "w", encoding: "UTF-8") { |io| io.write("\xff".b, "x") }
  rescue EncodingError => e
    p e.class
  end
  File.open(f, "w", encoding: "UTF-8") { |io| io.write("ok".b) }
  p File.binread(f).bytes
  begin
    File.open(f, "w:ISO-8859-1") { |io| io.write("あ") }
  rescue Encoding::UndefinedConversionError => e
    p e.class
  end
  File.open(f, "w") { |io| io.write("é".encode("ISO-8859-1")) }
  p File.binread(f).bytes
end
