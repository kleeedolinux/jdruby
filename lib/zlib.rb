# frozen_string_literal: false
# zlib for jdruby: the Ruby API of CRuby's ext/zlib (zlib 3.2.x) on top of the
# native streams in jdruby-core (zlib.so -> Zlib::Native, system libz).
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
    CHUNK = 16_384
    private_constant :CHUNK

    def initialize
      @in = "".b
      @out = "".b
      @avail_out = 0
      @finished = false
      @closed = false
    end

    def closed? = @closed
    alias ended? closed?

    def check_open
      raise Error, "stream is not ready" if @closed || !@h
    end
    private :check_open

    def finished?
      check_open
      @finished
    end
    alias stream_end? finished?

    def close
      check_open
      Native.close(@h)
      @h = nil
      @in = "".b
      @closed = true
      nil
    end
    alias end close

    def reset
      check_open
      Native.close(@h)
      @h = new_stream
      @in.clear
      @out.clear
      @avail_out = 0
      @finished = false
      nil
    end

    def stats
      check_open
      Native.stats(@h)
    end
    private :stats

    def total_in = stats[0]
    def total_out = stats[1]
    def adler = stats[2]
    def data_type = stats[3]
    def avail_in = @in.bytesize
    attr_reader :avail_out

    def avail_out=(value)
      check_open
      size = Integer.try_convert(value) || raise(TypeError, "no implicit conversion into Integer")
      raise RangeError, "out of range of int" unless size.between?(0, 0x7fff_ffff)
      @avail_out = size
      value
    end

    # libz writes to a temporary native buffer. Track Ruby's buffer space
    # separately, using the same growth increments as ext/zlib.
    def append_output(bytes)
      available = @avail_out
      available = 1024 if available.zero? && @out.empty?
      while bytes.bytesize > available
        capacity = @out.bytesize + available
        available += [[capacity / 2, 2048].max, CHUNK].min
      end
      @avail_out = available - bytes.bytesize
      @out << bytes
    end
    private :append_output

    def flush_next_in
      input = @in
      @in = "".b
      input
    end

    def flush_next_out(&blk)
      return output_chunks(@finished, &blk) if blk
      output = @out
      @out = "".b
      @avail_out = 0
      output
    end

    def set_dictionary(dict)
      check_open
      Native.set_dictionary(@h, dict)
    end

    # Remove bytes before yielding them. A non-local exit from the block
    # leaves the unconsumed suffix available for the next read.
    def output_chunks(flush, buffer = nil)
      index = 0
      data = flush_next_out
      begin
        while data.bytesize - index >= CHUNK || (flush && index < data.bytesize)
          chunk = data.byteslice(index, CHUNK)
          index += chunk.bytesize
          yield(buffer ? buffer.replace(chunk) : chunk)
        end
      ensure
        @out = data.byteslice(index..) + @out if index < data.bytesize
      end
      nil
    end
    private :output_chunks
  end

  class Deflate < ZStream
    def self.deflate(src, level = DEFAULT_COMPRESSION, &blk)
      src = String.try_convert(src) || raise(TypeError, "no implicit conversion into String")
      z = new(level)
      begin
        z.deflate(src, FINISH, &blk)
      ensure
        z.close
      end
    end

    def initialize(level = DEFAULT_COMPRESSION, wbits = MAX_WBITS, memlevel = DEF_MEM_LEVEL, strategy = DEFAULT_STRATEGY)
      super()
      @level = level || DEFAULT_COMPRESSION
      @wbits = wbits || MAX_WBITS
      @memlevel = memlevel || DEF_MEM_LEVEL
      @strategy = strategy || DEFAULT_STRATEGY
      @h = new_stream
    end

    def new_stream
      Native.deflate_new(@level, @wbits, @memlevel, @strategy)
    end
    private :new_stream

    def initialize_copy(other)
      super
      other.__send__(:check_open)
      @h = Native.deflate_copy(@h)
      @in = @in.dup
      @out = @out.dup
    end

    def step(src, flush)
      check_open
      unless src.nil?
        src = String.try_convert(src) || raise(TypeError, "no implicit conversion into String")
        return if src.empty? && (flush.nil? || flush == NO_FLUSH)
      end
      return if @finished && (src.nil? || (src.empty? && flush == FINISH))
      raise StreamError, "stream error" if @finished
      flush = FINISH if src.nil?
      append_output(Native.deflate_step(@h, src || "".b, flush || NO_FLUSH))
      @finished = true if flush == FINISH
    end
    private :step

    def deflate(src, flush = NO_FLUSH, &blk)
      step(src, flush)
      return output_chunks(@finished, &blk) if blk
      flush_next_out
    end

    def <<(src)
      step(src, NO_FLUSH)
      self
    end

    def finish(&blk)
      deflate(nil, FINISH, &blk)
    end

    def flush(flush = SYNC_FLUSH, &blk)
      check_open
      deflate("".b, flush || SYNC_FLUSH, &blk)
    end

    def params(level, strategy)
      check_open
      append_output(Native.deflate_params(@h, level, strategy))
      @level = level
      @strategy = strategy
      nil
    end
  end

  class Inflate < ZStream
    def self.inflate(src, &blk)
      src = String.try_convert(src) || raise(TypeError, "no implicit conversion into String")
      z = new
      begin
        result = z.inflate(src, &blk)
        z.finish unless z.finished?
        result
      ensure
        z.close
      end
    end

    def initialize(wbits = MAX_WBITS)
      super()
      @wbits = wbits || MAX_WBITS
      @h = new_stream
    end

    def new_stream = Native.inflate_new(@wbits)
    private :new_stream

    def step(src)
      check_open
      @in << src.b if src.is_a?(String)
      if !src.nil? && !src.is_a?(String)
        @in << (String.try_convert(src) || raise(TypeError, "no implicit conversion into String")).b
      end
      return if @finished
      loop do
        output, code, rest, msg = Native.inflate_step(@h, @in)
        @in = rest.zero? ? "".b : @in.byteslice(-rest, rest)
        append_output(output)
        case code
        when 0
          raise BufError, "buffer error" if src.nil?
        when 1
          @finished = true
        when 2
          dict = @dicts && @dicts[adler]
          raise NeedDict, "need dictionary" unless dict
          set_dictionary(dict)
          next
        when -2 then raise StreamError, msg
        when -3 then raise DataError, msg
        when -4 then raise MemError, msg
        else raise Error, msg
        end
        break
      end
    end
    private :step

    def inflate(src, buffer: nil, &blk)
      check_open
      unless buffer.nil?
        buffer = String.try_convert(buffer) || raise(TypeError, "no implicit conversion into String")
        buffer.clear
      end
      if @finished && !src.nil?
        self << src
        return buffer || "".b
      end
      step(src)
      begin
        return output_chunks(@finished, buffer, &blk) if blk
        output = flush_next_out
        buffer ? buffer.replace(output) : output
      ensure
        @out << flush_next_in if @finished && !@in.empty?
      end
    end

    def <<(src)
      step(src)
      @out << flush_next_in if @finished && !@in.empty?
      self
    end

    def finish(&blk)
      step(nil)
      @out << flush_next_in
      return output_chunks(true, &blk) if blk
      flush_next_out
    end

    def sync(src)
      check_open
      @in << src.b
      found, rest = Native.inflate_sync(@h, @in)
      @in = rest.zero? ? "".b : @in.byteslice(-rest, rest)
      found
    end

    def sync_point?
      check_open
      Native.inflate_sync_point(@h)
    end

    def add_dictionary(dict)
      check_open
      @dicts ||= {}
      @dicts[Zlib.adler32(dict)] = dict
      self
    end
  end

  def self.deflate(src, level = DEFAULT_COMPRESSION, &blk)
    Deflate.deflate(src, level, &blk)
  end

  def self.inflate(src, &blk)
    Inflate.inflate(src, &blk)
  end

  def self.gzip(src, level: nil, strategy: nil)
    src = String.try_convert(src) || raise(TypeError, "no implicit conversion into String")
    io = StringIO.new("".b)
    gz = GzipWriter.new(io, level, strategy)
    gz.write(src)
    gz.finish
    io.string
  end

  def self.gunzip(src)
    src = String.try_convert(src) || raise(TypeError, "no implicit conversion into String")
    GzipReader.__send__(:decode_string, src)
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

      def inspect
        return super if @input.nil?
        "#{super.chop}, input=#{@input.inspect}>"
      end
    end
    class NoFooter < Error; end
    class CRCError < Error; end
    class LengthError < Error; end

    def setup_io(io, opts)
      @io = io
      @closed = false
      ext = opts[:external_encoding]
      int = opts[:internal_encoding]
      if !ext && !int && (mode = opts[:encoding])
        ext, int = mode.is_a?(String) ? mode.split(":", 2) : [mode, nil]
      end
      @source = ext ? Encoding.find(ext) : Encoding.default_external
      @encoding = int && int != "-" ? Encoding.find(int) : @source
      @ecopts = opts.select { |key, _| [:invalid, :undef, :replace, :newline].include?(key) }
      if io.respond_to?(:path)
        begin
          @path = io.path
          def self.path = @path
        rescue IOError
          # An anonymous File need not have a path.
        end
      end
    end
    private :setup_io

    def encode_for_io(str)
      return str if @source == @encoding || @source == Encoding::BINARY
      str.encode(@source, **@ecopts)
    end
    private :encode_for_io

    def single_byte(value)
      return value.byteslice(0, 1).b if value.is_a?(String) && !value.empty?
      n = Integer.try_convert(value) || raise(TypeError, "no implicit conversion into Integer")
      (n & 255).chr(Encoding::BINARY)
    end
    private :single_byte

    def self.wrap(*args, **kw)
      gz = new(*args, **kw)
      return gz unless block_given?
      begin
        yield gz
      ensure
        gz.close unless gz.closed?
      end
    end

    def check_open
      raise Error, "closed gzip stream" if @closed
    end
    private :check_open

    def closed? = @closed
    def to_io
      check_open
      @io
    end
    def sync
      check_open
      !!@sync
    end

    def sync=(value)
      check_open
      @sync = !!value
      value
    end

    def mtime
      check_open
      @mtime || Time.at(0)
    end

    def os_code
      check_open
      @os_code
    end

    def level
      check_open
      @level
    end

    def orig_name
      check_open
      @orig_name&.dup
    end

    def comment
      check_open
      @comment&.dup
    end

    def crc
      check_open
      @crc
    end

    def close
      return if @closed
      io = finish
      io.close if io.respond_to?(:close)
      io
    end
  end

  class GzipReader < GzipFile
    include Enumerable

    def self.open(path, *args, **kw, &blk)
      io = File.open(path, "rb")
      wrap(io, *args, **kw, &blk)
    rescue Exception
      io.close if io && !io.closed?
      raise
    end

    def self.zcat(io, **kw)
      output = "".b unless block_given?
      loop do
        reader = new(io, **kw)
        begin
          if block_given?
            reader.each { |line| yield line }
          else
            output << reader.read.b
          end
          unused = reader.unused
        ensure
          reader.finish
        end
        io.pos -= unused.bytesize if unused
        break if io.pos >= io.size
      end
      output
    end

    def initialize(io, **opts)
      setup_io(io, opts)
      @stream = Inflate.new(-MAX_WBITS)
      @max_char_size = Native.max_char_size(@source)
      reset_buffers
      @raw = @single || "".b
      read_header
      @read_bytes = @raw.bytesize
      inflate_raw unless @raw.empty?
    rescue Exception
      @stream.close if @stream && !@stream.closed?
      raise
    end

    # Zlib.gunzip has all the input up front and distinguishes a short
    # string from a truncated file. It returns binary data from one member.
    def self.decode_string(src)
      reader = allocate
      reader.instance_variable_set(:@single, src.b)
      reader.__send__(:initialize, nil, external_encoding: Encoding::BINARY)
      begin
        reader.read
      ensure
        reader.finish
      end
    end
    private_class_method :decode_string

    def reset_buffers
      @lineno = @crc = @unget = @read_bytes = @offset = 0
      @footer = false
      @raw = "".b
      @data = "".b
    end
    private :reset_buffers

    # Keep compressed bytes after Z_STREAM_END for the trailer and #unused.
    # The uncompressed buffer holds just the unread part and the current
    # chunk. A short read never drains the underlying file or socket.
    def read_raw
      return false if @single
      str = if @io.respond_to?(:readpartial)
        @io.readpartial(2048)
      else
        @io.read(2048)
      end
      return false if str.nil?
      raise TypeError, "expected String" unless str.is_a?(String)
      return false if str.empty?
      @read_bytes += str.bytesize
      @raw << str.b
      true
    rescue EOFError
      false
    end
    private :read_raw

    def require_raw(size, message = "unexpected end of file", error = GzipFile::Error)
      while @raw.bytesize < size
        next if read_raw
        if @single && !(error == NoFooter && @raw.empty?)
          raise GzipFile::Error, "unexpected end of string"
        end
        input_error(error, message)
      end
    end
    private :require_raw

    def input_error(klass, message)
      e = klass.new(message)
      e.instance_variable_set(:@input, @raw.dup) unless @raw.empty?
      raise e
    end
    private :input_error

    def header_field
      offset = 0
      loop do
        if (end_at = @raw.byteindex("\0", offset))
          field = @raw.byteslice(0, end_at)
          @raw = @raw.byteslice(end_at + 1..)
          return field
        end
        offset = @raw.bytesize
        raise GzipFile::Error, "unexpected end of file" unless read_raw
      end
    end
    private :header_field

    def read_header
      require_raw(10, "not in gzip format")
      unless @raw.start_with?("\x1f\x8b".b)
        input_error(GzipFile::Error, "not in gzip format")
      end
      method = @raw.getbyte(2)
      raise GzipFile::Error, "unsupported compression method #{method}" unless method == 8
      flags = @raw.getbyte(3)
      raise GzipFile::Error, "multi-part gzip file is not supported" if flags & 2 != 0
      raise GzipFile::Error, "encrypted gzip file is not supported" if flags & 32 != 0
      raise GzipFile::Error, format("unknown flags 0x%02x", flags) if flags & 192 != 0
      @mtime = Time.at(@raw.byteslice(4, 4).unpack1("V"))
      xfl = @raw.getbyte(8)
      @level = xfl & 4 != 0 ? BEST_SPEED : (xfl & 2 != 0 ? BEST_COMPRESSION : DEFAULT_COMPRESSION)
      @os_code = @raw.getbyte(9)
      @raw = @raw.byteslice(10..)
      if flags & 4 != 0
        require_raw(2)
        length = 2 + @raw.unpack1("v")
        require_raw(length)
        @raw = @raw.byteslice(length..)
      end
      @orig_name = header_field if flags & 8 != 0
      @comment = header_field if flags & 16 != 0
    end
    private :read_header

    def inflate_raw
      if @offset > 0
        @data = @data.byteslice(@offset..)
        @offset = 0
      end
      @data << @stream.inflate(@raw)
      @raw = @stream.finished? ? @stream.flush_next_out : "".b
    end
    private :inflate_raw

    def remaining = @data.bytesize - @offset
    private :remaining

    def fill(size)
      until @stream.finished? || (size && remaining >= size)
        raise GzipFile::Error, "unexpected end of file" unless read_raw
        inflate_raw
      end
    end
    private :fill

    # Validate on the first read past EOF, #unused or #finish, after the
    # consumer has received all the bytes. #eof? only checks availability.
    def check_footer
      return if @footer
      @footer = true
      require_raw(8, "footer is not found", NoFooter)
      crc, size = @raw.unpack("VV")
      @raw = @raw.byteslice(8..)
      raise CRCError, "invalid compressed data -- crc error" if @crc != crc
      raise LengthError, "invalid compressed data -- length error" if @stream.total_out & 0xffff_ffff != size
    end
    private :check_footer

    # Bytes inserted by ungetc are visible to readers but not part of the
    # gzip member's CRC. Skip them even when split over several calls.
    def consume(count)
      data = @data.byteslice(@offset, count)
      @offset += count
      skip = [count, @unget].min
      @unget -= skip
      if count > skip
        @crc = Zlib.crc32(skip.zero? ? data : data.byteslice(skip..), @crc)
      end
      data
    end
    private :consume

    def text(data)
      data.force_encoding(@source)
      @encoding == @source ? data : data.encode(@encoding, **@ecopts)
    end
    private :text

    def read_bytes(len, outbuf, partial)
      n = Integer.try_convert(len) || raise(TypeError, "no implicit conversion into Integer")
      raise RangeError, "out of range of int" unless n.between?(-0x8000_0000, 0x7fff_ffff)
      raise ArgumentError, "negative length #{n} given" if n < 0
      raise TypeError, "expected String" unless outbuf.nil? || outbuf.is_a?(String)
      return outbuf ? outbuf.clear : "".b if n.zero?
      fill(partial ? 1 : n)
      if remaining.zero?
        check_footer
        outbuf&.clear
        raise EOFError, "end of file reached" if partial
        return nil
      end
      data = consume([remaining, n].min)
      outbuf ? outbuf.replace(data.force_encoding(outbuf.encoding)) : data
    end
    private :read_bytes

    def read(len = nil, outbuf = nil)
      check_open
      return read_bytes(len, outbuf, false) unless len.nil?
      fill(nil)
      if remaining.zero?
        check_footer
        return outbuf ? outbuf.clear : "".b
      end
      text(consume(remaining))
    end

    def readpartial(len, outbuf = nil)
      check_open
      read_bytes(len, outbuf, true)
    end

    def skip_newlines
      loop do
        fill(1)
        n = 0
        n += 1 while @data.getbyte(@offset + n) == 10
        return if n.zero?
        consume(n)
        return unless remaining.zero?
      end
    end
    private :skip_newlines

    def line_length(sep, limit)
      scan = 0
      loop do
        if sep && (index = @data.byteindex(sep, @offset + scan))
          length = index - @offset + sep.bytesize
          return length unless limit && length > limit
        end
        if limit && remaining >= limit
          return limit if @max_char_size == 1
          fill(limit + @max_char_size - 1)
          return Native.char_boundary(@data, @offset, limit, @source)
        end
        return remaining if @stream.finished?
        scan = [remaining + 1 - sep.bytesize, 0].max if sep
        fill(remaining + 1)
      end
    end
    private :line_length

    def read_next_line(sep = $/, limit = nil)
      check_open
      unless sep.nil? || sep.is_a?(String)
        str = String.try_convert(sep)
        if str
          sep = str
        elsif limit.nil?
          limit = sep
          sep = $/
        else
          raise TypeError, "no implicit conversion into String"
        end
      end
      unless limit.nil?
        limit = Integer.try_convert(limit) || raise(TypeError, "no implicit conversion into Integer")
        return "".b if limit.zero?
        limit = nil if limit < 0
      end
      paragraph = sep == ""
      if paragraph
        skip_newlines
        sep = "\n\n"
      end
      length = line_length(sep&.b, limit)
      if length.zero?
        check_footer
        return nil
      end
      data = consume(length)
      skip_newlines if paragraph
      @lineno += 1
      text(data)
    end
    private :read_next_line
    Native.__send__(:install_reader, self)

    def each_line(*args)
      return enum_for(:each_line, *args) unless block_given?
      raise ArgumentError, "invalid limit: 0 for each_line" if args.last == 0
      while (line = read_next_line(*args))
        yield line
      end
      self
    end
    alias each each_line

    def readlines(*args) = each_line(*args).to_a

    def getc
      check_open
      fill(@max_char_size)
      if remaining.zero?
        check_footer
        return nil
      end
      text(consume(Native.char_boundary(@data, @offset, 1, @source)))
    end

    def getbyte
      check_open
      read_bytes(1, nil, false)&.getbyte(0)
    end

    def readchar = getc || raise(EOFError, "end of file reached")
    def readbyte = getbyte || raise(EOFError, "end of file reached")

    def each_char
      return enum_for(:each_char) unless block_given?
      while (char = getc)
        yield char
      end
      nil
    end

    def each_byte
      return enum_for(:each_byte) unless block_given?
      while (byte = getbyte)
        yield byte
      end
      nil
    end

    def push_back(bytes)
      @unget += bytes.bytesize
      @data = bytes.b + @data.byteslice(@offset..)
      @offset = 0
      nil
    end
    private :push_back

    def ungetc(c)
      check_open
      return ungetbyte(c) if c.is_a?(Integer)
      str = String.try_convert(c) || raise(TypeError, "no implicit conversion into String")
      push_back(encode_for_io(str))
    end

    def ungetbyte(c)
      check_open
      push_back(single_byte(c))
    end

    def eof?
      check_open
      fill(1)
      remaining.zero?
    end
    alias eof eof?

    def pos
      check_open
      @stream.total_out - remaining
    end
    alias tell pos

    def lineno
      check_open
      @lineno
    end

    def lineno=(value)
      check_open
      @lineno = Integer.try_convert(value) || raise(TypeError, "no implicit conversion into Integer")
      value
    end

    def rewind
      check_open
      @io.seek(-@read_bytes, IO::SEEK_CUR)
      @stream.reset
      reset_buffers
      0
    end

    def unused
      return if @closed || !@stream.finished? || !remaining.zero?
      check_footer
      @raw.dup unless @raw.empty?
    end

    def external_encoding
      check_open
      @encoding
    end

    def finish
      check_open
      begin
        check_footer if @stream.finished? && remaining.zero?
      ensure
        @stream.close
        @closed = true
        @data = @raw = @single = nil
      end
      @io
    end
  end

  class GzipWriter < GzipFile
    def self.open(path, level = nil, strategy = nil, **kw, &blk)
      io = File.open(path, "wb")
      wrap(io, level, strategy, **kw, &blk)
    rescue Exception
      io.close if io && !io.closed?
      raise
    end

    def check_header
      check_open
      raise GzipFile::Error, "header is already written" if @header
    end
    private :check_header

    def mtime=(time)
      check_header
      seconds = Integer(time)
      raise RangeError, "out of range of unsigned int" unless seconds.between?(-0x8000_0000, 0xffff_ffff)
      @mtime = Time.at(seconds & 0xffff_ffff)
      time
    end

    def header_string(value)
      check_header
      str = String.try_convert(value) || raise(TypeError, "no implicit conversion into String")
      str.b.partition("\0").first.force_encoding(str.encoding)
    end
    private :header_string

    def orig_name=(value)
      @orig_name = header_string(value)
      value
    end

    def comment=(value)
      @comment = header_string(value)
      value
    end

    def initialize(io, level = nil, strategy = nil, **kw)
      if strategy.is_a?(Hash)
        kw = strategy.merge(kw)
        strategy = nil
      elsif level.is_a?(Hash) && strategy.nil?
        kw = level.merge(kw)
        level = nil
      end
      setup_io(io, kw)
      @level = level || DEFAULT_COMPRESSION
      @strategy = strategy || DEFAULT_STRATEGY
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
      check_open
      n = 0
      strs.each do |s|
        s = encode_for_io(s.is_a?(String) ? s : s.to_s).b
        data = @zs.deflate(s, @sync ? SYNC_FLUSH : NO_FLUSH)
        @crc = Zlib.crc32(s, @crc)
        @size += s.bytesize
        __out(data)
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
      @mtime ||= Time.at(Time.now.to_i)
      mtime = @mtime.to_i
      xfl = @level == BEST_COMPRESSION ? 2 : (@level == BEST_SPEED ? 4 : 0)
      h = [0x1f, 0x8b, 8, flg, mtime, xfl, @os_code].pack("CCCCVCC")
      h << @orig_name.b << "\0" if @orig_name
      h << @comment.b << "\0" if @comment
      h
    end

    def __out(data)
      return if @header && data.empty?
      @io.write(__header + data)
      @io.flush if @sync && @io.respond_to?(:flush)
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
      write(single_byte(c))
      c
    end

    def flush(flush = SYNC_FLUSH)
      check_open
      flush = SYNC_FLUSH if flush.nil?
      __out(@zs.flush(flush)) unless flush == NO_FLUSH || @zdone
      # flush(FINISH) ends the deflate stream: #finish then adds only the footer
      # (compat5: msgpack packer_spec, a 2nd final block was read as the CRC)
      @zdone = true if flush == FINISH
      @io.flush if @io.respond_to?(:flush)
      self
    end
    def pos
      check_open
      @size
    end
    alias tell pos

    def finish
      check_open
      begin
        body = @zdone ? "".b : @zs.finish
        __out(body + [@crc, @size & 0xffffffff].pack("VV"))
      ensure
        @zs.close
        @closed = true
      end
      @io
    end

  end
end
