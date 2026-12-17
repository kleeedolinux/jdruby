# IO.write / IO#write: encoding, open_args, newline conversion (CRuby 4.0.9)
require "tmpdir"
Dir.mktmpdir do |d|
  fn = File.join(d, "a.txt")
  p IO.write(fn, "hi", mode: "w", encoding: Encoding::UTF_32LE)
  p File.binread(fn).bytes
  p IO.write(fn, "hi", open_args: ["w", nil, {encoding: Encoding::UTF_32LE}])
  p IO.write(fn, "hi", 2, mode: "r", encoding: Encoding::UTF_32LE, open_args: ["w"])
  p File.binread(fn)
  begin
    IO.write(fn, "hi", open_args: [{encoding: Encoding::UTF_32LE, binmode: true}])
  rescue IOError => e
    p e
  end
  p IO.write(fn, "hi", open_args: ["w", {encoding: Encoding::UTF_32LE, binmode: true}])
  p IO.write(fn, "hi", open_args: [{encoding: Encoding::UTF_32LE, binmode: true, mode: "w"}])
  begin
    IO.write(fn, "hi", open_args: [{encoding: Encoding::UTF_32LE, binmode: true, flags: File::CREAT}])
  rescue IOError => e
    p e
  end
  File.open(fn, "w") { |f| f.write("x".encode("UTF-16LE")) }
  p File.binread(fn).bytes
  File.open(fn, "w:UTF-16LE") { |f| p f.write("hé") }
  p File.binread(fn).bytes
  File.open(fn, "w", newline: :crlf) { |f| f.write("Hëllö\n".encode("ISO-8859-1")) }
  p File.binread(fn)
  File.open(fn, "w", newline: :crlf, encoding: "ASCII-8BIT") { |f| f.write("ab\n".b) }
  p File.binread(fn)
  File.open(fn, "w", newline: :crlf) { |f| f.write("a\nb\n") }
  p File.binread(fn)
  File.open(fn, "w", newline: :cr) { |f| f.puts("a"); f.write("b\nc") }
  p File.binread(fn)
  File.write(fn, "")
  File.open(fn, "r") do |f|
    p f.write("")
    begin
      f.write("x")
    rescue IOError => e
      p e
    end
  end
  File.open(fn, "w:ISO-8859-1") { |f| f.write("é") }
  p File.binread(fn).bytes
  File.open(fn, "w", external_encoding: "UTF-16BE") { |f| f.print("a", "b"); f.puts("c") }
  p File.binread(fn).bytes
end
