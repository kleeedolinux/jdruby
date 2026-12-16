# ruby-vips with the real libvips (jdruby-native FFI layer): struct-pointer callback
$stdout.sync = true
# args, Pointer.new(type, addr), GValue boxing, enums/flags, arrays, images in memory
require "vips"
im = Vips::Image.black(4, 3)
p [im.width, im.height, im.bands, im.format, im.interpretation]
p (im + 5).avg
a = Vips::Image.new_from_array([[1, 2], [3, 4]])
p [a.avg, a.max, a.min, a.width, a.height]
p a.to_a
b = (a * 2 + 1).cast(:uchar)
p b.to_a, b.format
p a.get_fields.sort.first(3)
c = Vips::Image.new_from_array([[1, 2, 3]], 2, 0)
p [c.get("scale"), c.get("offset")]
png = b.write_to_buffer(".png")
p png.byteslice(1, 3)
d = Vips::Image.new_from_buffer(png, "")
p [d.width, d.height, d.avg.round(3)]
e = d.resize(2)
p [e.width, e.height]
t = Vips::Image.text("hi", dpi: 72)
p t.bands
p Vips::Image.black(2, 2, bands: 3).bandsplit.length
p (a > 2).to_a
p a.stats.to_a[0].flatten.map { |x| x.round(3) }
