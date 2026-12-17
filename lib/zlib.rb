# frozen_string_literal: false
# zlib for jdruby: the Ruby API of CRuby's ext/zlib (zlib 3.2.x) on top of the
# native one-shot primitives in jdruby-core (zlib.so -> Zlib::Native, system libz).
# Streams are buffered: Deflate/Inflate compress or expand at #finish (or per
# call in one shot); GzipReader reads the whole member from its IO first.
require "zlib.so"
require "stringio"

module Zlib
  VERSION = "3.2.3"
  ZLIB_VERSION = zlib_version

  class Error < StandardError; end
  class StreamEnd < Error; end
  class NeedDict < Error; end
  class DataError < Error; end
  class StreamError < Error; end
  class MemError < Error; end
  class BufError < Error; end
  class VersionError < Error; end
  class InProgressError < Error; end

  NO_COMPRESSION = 0
  BEST_SPEED = 1
  BEST_COMPRESSION = 9
  DEFAULT_COMPRESSION = -1
  FILTERED = 1
  HUFFMAN_ONLY = 2
  RLE = 3
  FIXED = 4
  DEFAULT_STRATEGY = 0
  MAX_WBITS = 15
  DEF_MEM_LEVEL = 8
  MAX_MEM_LEVEL = 9
  NO_FLUSH = 0
  PARTIAL_FLUSH = 1
  SYNC_FLUSH = 2
  FULL_FLUSH = 3
  FINISH = 4
  BLOCK = 5
  BINARY = 0
  ASCII = 1
  TEXT = 1
  UNKNOWN = 2
  OS_CODE = 3
  OS_UNIX = 3
  OS_MSDOS = 0
  OS_UNKNOWN = 255

  class ZStream
    attr_reader :total_in, :total_out

    def initialize
      @in = "".b
      @out = "".b
      @total_in = 0
      @total_out = 0
      @finished = false
      @closed = false
    end

    def finished?; @finished; end
    alias stream_end? finished?
    def closed?; @closed; end
    alias ended? closed?
    def close; @closed = true; nil; end
    alias end close
    def reset; @in = "".b; @out = "".b; @finished = false; nil; end
    def data_type; BINARY; end
    def adler; 1; end
    def avail_in; @in.bytesize; end
    def avail_out; 0; end

    def flush_next_out
      o = @out
      @out = "".b
      o
    end
  end

  class Deflate < ZStream
    # with a block, the output is yielded in 16 KB chunks (zlib.c's output buffer) -> nil
    def self.deflate(src, level = DEFAULT_COMPRESSION, &blk)
      out = Native.deflate(src.to_s, level, MAX_WBITS, DEFAULT_STRATEGY)
      return out unless blk
      i = 0
      while i < out.bytesize
        blk.call(out.byteslice(i, 16384))
        i += 16384
      end
      nil
    end

    def initialize(level = DEFAULT_COMPRESSION, wbits = MAX_WBITS, memlevel = DEF_MEM_LEVEL, strategy = DEFAULT_STRATEGY)
      super()
      @level = level || DEFAULT_COMPRESSION
      @wbits = wbits || MAX_WBITS
      @strategy = strategy || DEFAULT_STRATEGY
    end

    # A real libz stream (Native.deflate_*): output comes out as zlib produces it, so
    # #flush(SYNC_FLUSH) returns everything compressed so far (rack Deflater streams parts).
    def deflate(src, flush = NO_FLUSH, &blk)
      s = src.nil? ? "".b : src.to_s.b
      return flush_next_out if @finished && s.empty?
      @total_in += s.bytesize
      out = flush_next_out + __step(s, flush)
      @finished = true if flush == FINISH
      return out unless blk
      # block form: every full 16 KB of output is yielded (taken out first, so a `break`
      # leaves the rest buffered for #finish); a FINISH yields the tail too
      @out = out
      while @out.bytesize >= 16384 || (flush == FINISH && !@out.empty?)
        c = @out.byteslice(0, 16384)
        @out = @out.byteslice(c.bytesize..)
        blk.call(c)
      end
      nil
    end

    # output of << stays buffered until the next #deflate / #flush / #finish (as zlib's)
    def <<(src)
      s = src.to_s.b
      @total_in += s.bytesize
      @out << __step(s, NO_FLUSH)
      self
    end

    def finish
      return flush_next_out if @finished
      out = flush_next_out + __step("".b, FINISH)
      @finished = true
      out
    end

    def flush(flush = SYNC_FLUSH)
      return "".b if flush == NO_FLUSH
      flush_next_out + __step("".b, flush)
    end

    def close
      Native.deflate_end(@h) if @h
      @h = nil
      super
    end
    alias end close

    def reset
      Native.deflate_end(@h) if @h
      @h = nil
      super
    end

    def __step(s, flush)
      @h ||= Native.deflate_new(@level, @wbits, @strategy)
      o = Native.deflate_step(@h, s, flush)
      if flush == FINISH
        Native.deflate_end(@h)
        @h = nil
      end
      @total_out += o.bytesize
      o
    end
    private :__step

    def params(level, strategy)
      @level = level
      @strategy = strategy
      nil
    end

    def set_dictionary(dict)
      raise StreamError, "stream error" unless dict
      dict
    end
  end

  class Inflate < ZStream
    def self.inflate(src)
      z = new
      begin
        o = z.inflate(src)
        o << z.finish
      ensure
        z.close
      end
    end

    CHUNK = 16_384
    private_constant :CHUNK

    def initialize(wbits = MAX_WBITS)
      super()
      @wbits = wbits || MAX_WBITS
    end

    def inflate(src, buffer: nil, &blk)
      if blk
        # zlib 3.x: with a block, output is yielded in output-buffer chunks (16 KiB) instead
        # of returned; what a break leaves unyielded comes out of the next finish
        __yield_chunks(inflate(src), &blk)
        return nil
      end
      # a real libz stream (Native.inflate_*): every call returns what the input so far
      # decompresses to (rack's tests inflate a streamed gzip body part by part)
      s = src.nil? ? "".b : src.to_s.b
      out = "".b
      if @finished
        # after the end of the stream the input passes through (zstream_append_buffer2)
        out = s.dup
      elsif !s.empty? || @h
        @h ||= Native.inflate_new(@wbits)
        out, ended, rest = Native.inflate_step(@h, s)
        @total_in += s.bytesize - rest
        @total_out += out.bytesize
        if ended
          @finished = true
          @unused = rest > 0 ? s.byteslice(s.bytesize - rest, rest) : nil
          Native.inflate_end(@h)
          @h = nil
        end
      end
      if buffer
        buffer.replace(out)
        return buffer
      end
      out
    end

    def <<(src)
      @pending ||= "".b
      @pending << inflate(src)
      self
    end

    def __yield_chunks(o)
      @yq = (0...o.bytesize).step(CHUNK).map { |i| o.byteslice(i, CHUNK) }
      while (c = @yq.shift)
        yield c
      end
      @yq = nil
    end
    private :__yield_chunks

    def finish(&blk)
      left = @yq ? @yq.join : "".b
      @yq = nil
      o = left + (@pending || "".b) + inflate(nil)
      @pending = nil
      # the end of the stream not reached: the input was cut short
      raise BufError, "buffer error" if !@finished && @total_in > 0
      # input that followed the end of the stream comes out with the rest (rb_inflate_finish)
      o << @unused if @unused && !@unused_out
      @unused_out = true if @unused
      if blk
        __yield_chunks(o, &blk)
        return nil
      end
      o
    end

    def unused
      u = @unused
      u.nil? || u.empty? ? nil : u
    end

    def sync(_src); false; end
    def sync_point?; false; end
    def set_dictionary(dict); dict; end

    def close
      Native.inflate_end(@h) if @h
      @h = nil
      super
    end
    alias end close

    def reset
      Native.inflate_end(@h) if @h
      @h = nil
      @unused = nil
      @unused_out = nil
      @yq = nil
      super
    end
  end

  def self.deflate(src, level = DEFAULT_COMPRESSION)
    Deflate.deflate(src, level)
  end

  def self.inflate(src)
    Inflate.inflate(src)
  end

  def self.gzip(src, level: nil, strategy: nil)
    io = StringIO.new("".b)
    gz = GzipWriter.new(io, level, strategy)
    gz.write(src)
    gz.finish
    io.string
  end

  def self.gunzip(src)
    data, _used = Native.inflate(src.to_s.b, MAX_WBITS + 16)
    data
  rescue DataError, BufError => e
    raise GzipFile.trailer_error(e)
  end

  def self.crc_table
    @crc_table ||= (0...256).map do |n|
      c = n
      8.times { c = (c & 1) == 1 ? 0xedb88320 ^ (c >> 1) : c >> 1 }
      c
    end
  end

  class GzipFile
    class Error < Zlib::Error
      attr_reader :input
    end
    class NoFooter < Error; end
    class CRCError < Error; end
    class LengthError < Error; end

    # inflate's gzip-trailer messages -> CRuby's GzipFile error classes
    def self.trailer_error(e)
      case e.message
      when /incorrect data check/ then CRCError.new("invalid compressed data -- crc error")
      when /incorrect length check/ then LengthError.new("invalid compressed data -- length error")
      else Error.new(e.message)
      end
    end

    def self.wrap(*args, **kw)
      gz = new(*args, **kw)
      return gz unless block_given?
      begin
        yield gz
      ensure
        gz.close unless gz.closed?
      end
    end

    attr_reader :mtime, :orig_name, :comment, :os_code, :level
    def closed?; @closed; end
    def to_io; @io; end
    def sync; false; end
    def sync=(v); v; end
    def crc; Zlib.crc32(@data || ""); end
  end

  class GzipReader < GzipFile
    include Enumerable

    def self.open(path, *args, **kw, &blk)
      wrap(File.open(path, "rb"), *args, **kw, &blk)
    end

    def self.zcat(io, **kw)
      out = +""
      loop do
        gz = new(io, **kw)
        out << gz.read
        rest = gz.unused
        gz.finish
        break unless rest
        io = StringIO.new(rest)
      end
      out
    end

    attr_reader :lineno

    def initialize(io, opts = {}, **kw)
      @io = io
      @closed = false
      @lineno = 0
      raw = io.read || "".b
      raw = raw.b
      raise GzipFile::Error, "not in gzip format" if raw.bytesize < 10 || raw.getbyte(0) != 0x1f || raw.getbyte(1) != 0x8b
      parse_header(raw)
      begin
        @data, used = Native.inflate(raw, MAX_WBITS + 16)
      rescue Zlib::Error => e
        raise GzipFile.trailer_error(e)
      end
      @unused = raw.bytesize > used ? raw.byteslice(used..) : nil
      enc = kw[:external_encoding] || kw[:encoding] || (opts.is_a?(Hash) && (opts[:external_encoding] || opts[:encoding]))
      @data.force_encoding(enc || Encoding.default_external)
      @sio = StringIO.new(@data)
    end

    def parse_header(raw)
      flg = raw.getbyte(3)
      @mtime = Time.at(raw.byteslice(4, 4).unpack1("V"))
      xfl = raw.getbyte(8)
      @level = xfl == 2 ? BEST_COMPRESSION : (xfl == 4 ? BEST_SPEED : DEFAULT_COMPRESSION)
      @os_code = raw.getbyte(9)
      pos = 10
      if flg & 4 != 0
        xlen = raw.byteslice(pos, 2).unpack1("v")
        pos += 2 + xlen
      end
      if flg & 8 != 0
        e = raw.index("\0", pos)
        @orig_name = raw.byteslice(pos...e)
        pos = e + 1
      end
      if flg & 16 != 0
        e = raw.index("\0", pos)
        @comment = raw.byteslice(pos...e)
      end
    end
    private :parse_header

    def read(len = nil, outbuf = nil)
      r = @sio.read(len, outbuf)
      r
    end

    def readpartial(len, outbuf = nil)
      @sio.readpartial(len, outbuf)
    end

    def gets(*args, **kw)
      l = @sio.gets(*args, **kw)
      @lineno += 1 if l
      l
    end

    def readline(*args, **kw)
      gets(*args, **kw) or raise EOFError, "end of file reached"
    end

    def each_line(*args, **kw)
      return enum_for(:each_line, *args, **kw) unless block_given?
      while (l = gets(*args, **kw))
        yield l
      end
      self
    end
    alias each each_line

    def readlines(*args, **kw)
      each_line(*args, **kw).to_a
    end

    def getc; @sio.getc; end
    def readchar; @sio.readchar; end
    def getbyte; @sio.getbyte; end
    def readbyte; @sio.readbyte; end
    def each_char(&b); @sio.each_char(&b); self; end
    def each_byte(&b); @sio.each_byte(&b); self; end
    def ungetc(c); @sio.ungetc(c); nil; end
    def ungetbyte(c); @sio.ungetbyte(c); nil; end
    def eof?; @sio.eof?; end
    alias eof eof?
    def pos; @sio.pos; end
    alias tell pos
    def rewind; @sio.rewind; @lineno = 0; 0; end
    def unused; @unused; end
    def external_encoding; @data.encoding; end

    def finish
      @closed = true
      @io
    end

    def close
      @closed = true
      @io.close if @io.respond_to?(:close)
      @io
    end
  end

  class GzipWriter < GzipFile
    def self.open(path, level = nil, strategy = nil, **kw, &blk)
      wrap(File.open(path, "wb"), level, strategy, **kw, &blk)
    end

    attr_writer :mtime, :orig_name, :comment

    def initialize(io, level = nil, strategy = nil, **kw)
      @io = io
      @level = level || DEFAULT_COMPRESSION
      @strategy = strategy || DEFAULT_STRATEGY
      @closed = false
      @mtime = nil
      @os_code = OS_CODE
      # streamed: raw deflate data goes to the IO as zlib emits it (header first), so
      # #flush hands everything written so far to the IO (rack Deflater)
      @zs = Deflate.new(@level, -MAX_WBITS, DEF_MEM_LEVEL, @strategy)
      @crc = 0
      @size = 0
      @header = false
    end

    def write(*strs)
      n = 0
      strs.each do |s|
        s = s.to_s.b
        @crc = Zlib.crc32(s, @crc)
        @size += s.bytesize
        __out(@zs.deflate(s, NO_FLUSH))
        n += s.bytesize
      end
      n
    end

    # the gzip header ("" once written): it goes out in the same io.write as the first
    # compressed bytes, as CRuby's gzfile buffer does (rack's writer may raise per call)
    def __header
      return "".b if @header
      @header = true
      flg = 0
      flg |= 8 if @orig_name
      flg |= 16 if @comment
      mtime = (@mtime || Time.now).to_i
      xfl = @level == BEST_COMPRESSION ? 2 : (@level == BEST_SPEED ? 4 : 0)
      h = [0x1f, 0x8b, 8, flg, mtime, xfl, @os_code].pack("CCCCVCC")
      h << @orig_name.b << "\0" if @orig_name
      h << @comment.b << "\0" if @comment
      h
    end

    def __out(data)
      return if data.empty?
      @io.write(__header + data)
    end
    private :__header, :__out

    def <<(s)
      write(s)
      self
    end

    def print(*args)
      args = [$_] if args.empty?
      write(*args.map(&:to_s))
      nil
    end

    def puts(*args)
      sio = StringIO.new
      sio.puts(*args)
      write(sio.string)
      nil
    end

    def printf(*args)
      write(format(*args))
      nil
    end

    def putc(c)
      write(c.is_a?(Integer) ? c.chr : c.to_s[0])
      c
    end

    def flush(flush = SYNC_FLUSH)
      __out(@zs.flush(flush)) unless flush == NO_FLUSH || @zdone
      # flush(FINISH) ends the deflate stream: #finish then adds only the footer
      # (compat5: msgpack packer_spec, a 2nd final block was read as the CRC)
      @zdone = true if flush == FINISH
      @io.flush if @io.respond_to?(:flush)
      self
    end
    def pos; @size; end
    alias tell pos

    def finish
      body = @zdone ? "".b : @zs.finish
      @zs.close
      @io.write(__header + body + [@crc, @size & 0xffffffff].pack("VV"))
      @closed = true
      @io
    end

    def close
      io = finish
      io.close if io.respond_to?(:close)
      io
    end
  end
end
