# Auto-binding from a C header: zlib.h -> functions, structs, constants, no hand signatures.
Z = Native.header("zlib.h", lib: "z")
p Z::Z_OK, Z::Z_STREAM_END, Z::Z_BUF_ERROR, Z::Z_BEST_COMPRESSION, Z::Z_DEFLATED
p Z::ZLIB_VERSION == Z.zlibVersion
p Z.crc32(0, "hello", 5) == 0x3610a686
p Z.adler32(1, "Wikipedia", 9) == 0x11E60398
data = "The quick brown fox jumps over the lazy dog. " * 40
bound = Z.compressBound(data.bytesize)
dst = Native.alloc(bound)
dlen = Native.alloc(8)
dlen.put(:ulong, 0, bound)
p Z.compress(dst, dlen, data, data.bytesize) == Z::Z_OK
clen = dlen.get(:ulong, 0)
p clen < data.bytesize / 10
out = Native.alloc(data.bytesize)
olen = Native.alloc(8)
olen.put(:ulong, 0, data.bytesize)
p Z.uncompress(out, olen, dst, clen) == Z::Z_OK
p out.get_bytes(0, olen.get(:ulong, 0)) == data
p Z::Z_stream.size, Z::Z_stream.offset_of(:avail_in), Z::Z_stream.members.first(4)
# streaming API with the bound struct (deflateInit_ is the real symbol behind the macro)
s = Z::Z_stream.new
p Z.deflateInit_(s, 9, Z::ZLIB_VERSION, Z::Z_stream.size) == Z::Z_OK
s.next_in = data
s.avail_in = data.bytesize
s.next_out = dst
s.avail_out = bound
p Z.deflate(s, Z::Z_FINISH) == Z::Z_STREAM_END
p s.total_in == data.bytesize, s.total_out > 0
p Z.deflateEnd(s) == Z::Z_OK
p Z.native_functions.size > 50
p Z.zError(Z::Z_DATA_ERROR)
