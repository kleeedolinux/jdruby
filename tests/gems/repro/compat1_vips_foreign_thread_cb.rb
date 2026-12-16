# A C library calling an ffi callback from its own worker thread (libvips SourceCustom
# on_read): jdruby aborts with "JDGC: allocation from a thread that is not registered".
# CRuby 4.0.9 + ffi: prints [3, 3, 3].
require "vips"
data = Vips::Image.black(3, 3).write_to_buffer(".png")
pos = 0
src = Vips::SourceCustom.new
src.on_read do |len|
  chunk = data.byteslice(pos, len)
  pos += chunk ? chunk.bytesize : 0
  chunk
end
im = Vips::Image.new_from_source(src, "")
p [im.width, im.height, (im.avg + 3).to_i]
