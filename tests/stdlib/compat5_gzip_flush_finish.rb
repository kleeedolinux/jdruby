# GzipWriter#flush(Zlib::FINISH) then #close: one deflate stream + footer
require 'zlib'
require 'stringio'
io = StringIO.new
w = Zlib::GzipWriter.new(io)
w.mtime = 0
w.sync = true
w.write("hello " * 3)
w << "world"
w.flush(Zlib::FINISH)
w.close
s = io.string
p s.bytesize > 18
p Zlib::GzipReader.wrap(StringIO.new(s)) { |gz| gz.read }
io = StringIO.new
w = Zlib::GzipWriter.new(io)
w.mtime = 0
w.write("abc")
w.flush
w.write("def")
w.close
p Zlib::GzipReader.wrap(StringIO.new(io.string)) { |gz| gz.read }
