# frozen_string_literal: false
# IO::Buffer (CRuby 4.0 io_buffer.c semantics) on top of binary Strings.
# Memory is a Mem object: a binary String (internal/mapped/private/string-backed)
# or a dup'ed file descriptor accessed with pread/pwrite (shared file mapping, so
# writes are visible to other processes like a MAP_SHARED mapping).
# Slices reference their root buffer and the Mem they were cut from; a slice is
# valid while the root still owns that Mem and the range fits.
class IO
  class Buffer
    include Comparable

    class LockedError < RuntimeError; end
    class AllocationError < RuntimeError; end
    class AccessError < RuntimeError; end
    class InvalidatedError < RuntimeError; end
    class MaskError < ArgumentError; end

    EXTERNAL = 1
    INTERNAL = 2
    MAPPED = 4
    SHARED = 8
    LOCKED = 32
    PRIVATE = 64
    READONLY = 128
    FILE_ = 16      # internal: mapped from a file
    SLICE_ = 256    # internal: slice of another buffer
    PAGE_SIZE = 4096
    DEFAULT_SIZE = 65536
    LITTLE_ENDIAN = 4
    BIG_ENDIAN = 8
    HOST_ENDIAN = 4
    NETWORK_ENDIAN = 8

    TYPES = {
      U8: [1, "C", "C"], S8: [1, "c", "C"],
      u16: [2, "S<", "S<"], U16: [2, "S>", "S>"], s16: [2, "s<", "S<"], S16: [2, "s>", "S>"],
      u32: [4, "L<", "L<"], U32: [4, "L>", "L>"], s32: [4, "l<", "L<"], S32: [4, "l>", "L>"],
      u64: [8, "Q<", "Q<"], U64: [8, "Q>", "Q>"], s64: [8, "q<", "Q<"], S64: [8, "q>", "Q>"],
      f32: [4, "e", "e"], F32: [4, "g", "g"], f64: [8, "E", "E"], F64: [8, "G", "G"],
    }.freeze
    private_constant :TYPES, :FILE_, :SLICE_

    class Mem # :nodoc:
      attr_accessor :str, :io, :ioff, :keep, :string_owner
      attr_reader :addr
      @@next = 0x5a3c_1e40_0000
      def initialize(str = nil, io = nil, ioff = 0)
        @str = str
        @io = io
        @ioff = ioff
        @keep = false
        @addr = (@@next += 0x1000)
      end

      def get(off, len)
        return "".b if len <= 0
        if @io
          s = @io.pread(len, @ioff + off) rescue "".b
          s = s.b
          s << ("\0" * (len - s.bytesize)) if s.bytesize < len
          s
        else
          @str.byteslice(off, len).b
        end
      end

      def put(off, s)
        return if s.empty?
        if @io
          @io.pwrite(s, @ioff + off)
        elsif @string_owner
          IO.__send__(:__buffer_write, @str, off, s)
        elsif @str.encoding == Encoding::BINARY
          @str.bytesplice(off, s.bytesize, s)
        else
          i = 0
          s.each_byte { |b| @str.setbyte(off + i, b); i += 1 }
        end
      end

      def close
        @io&.close rescue nil
        @io = nil
      end
    end
    private_constant :Mem

    @@warned = false

    def self.size_of(type)
      return type.sum { |t| size_of(t) } if type.is_a?(Array)
      t = TYPES[type] or raise ArgumentError, "Invalid type name!"
      t[0]
    end

    def self.for(string)
      raise TypeError, "no implicit conversion of #{string.nil? ? 'nil' : string.class} into String" unless string.is_a?(String)
      b = allocate
      if block_given?
        m = Mem.new(string)
        m.string_owner = string
        b.__send__(:__setup, m, string.bytesize, EXTERNAL | (string.frozen? ? READONLY : 0))
        begin
          if string.frozen?
            yield b
          else
            IO.__send__(:__buffer_for, string) { yield b }
          end
        ensure
          b.__send__(:__force_free)
        end
      else
        m = Mem.new(string.b)
        m.keep = true
        b.__send__(:__setup, m, string.bytesize, EXTERNAL | READONLY)
        b
      end
    end

    # IO#read exposes a temporary writable buffer to the fiber scheduler.
    def self.__scheduler_read(scheduler, io, size)
      bytes = ("\0" * size).b
      count = self.for(bytes) { |buffer| scheduler.io_read(io, buffer, 0, 0) }
      return count if count <= 0
      bytes.byteslice(0, count)
    end
    private_class_method :__scheduler_read

    def self.string(length)
      raise LocalJumpError, "no block given" unless block_given?
      length = Integer.try_convert(length) || raise(TypeError, "no implicit conversion of #{length.class} into Integer")
      raise RangeError, "bignum too big to convert into 'long'" if length >= 2**63
      raise ArgumentError, "negative string size (or size too big)" if length < 0
      str = ("\0" * length).b
      b = allocate
      b.__send__(:__setup, Mem.new(str), length, EXTERNAL)
      begin
        yield b
      ensure
        b.__send__(:__force_free)
      end
      str
    end

    def self.map(file, size = nil, offset = 0, flags = 0)
      fsize = file.size
      if size.nil?
        raise ArgumentError, "Invalid negative or zero file size!" if fsize <= 0
      else
        raise TypeError, "not an Integer" unless size.is_a?(Integer)
        raise ArgumentError, "Size can't be zero!" if size == 0
        raise ArgumentError, "Size can't be negative!" if size < 0
        raise ArgumentError, "Size can't be larger than file size!" if size > fsize
      end
      unless offset.is_a?(Integer)
        o = offset.respond_to?(:to_int) ? offset.to_int : nil
        raise TypeError, offset.nil? ? "no implicit conversion from nil to integer" : "no implicit conversion of #{offset.class} into Integer" unless o.is_a?(Integer)
        offset = o
      end
      raise ArgumentError, "Offset can't be negative!" if offset < 0
      flags = Integer(flags)
      if size.nil?
        size = fsize - offset
        raise ArgumentError, "Offset too large!" if size <= 0
      elsif offset + size > fsize
        raise ArgumentError, "Offset too large!"
      end
      b = allocate
      if flags & PRIVATE != 0
        m = Mem.new((file.pread(size, offset) rescue "".b).b)
        b.__send__(:__setup, m, size, MAPPED | FILE_ | PRIVATE | (flags & READONLY))
      else
        if flags & READONLY == 0
          writable = begin
            file.fcntl(3) & 3 != 0 # F_GETFL & O_ACCMODE
          rescue NotImplementedError, ArgumentError, NoMethodError
            true
          end
          raise Errno::EACCES, "mmap" unless writable
        end
        m = Mem.new(nil, file.dup, offset)
        b.__send__(:__setup, m, size, EXTERNAL | MAPPED | FILE_ | SHARED | (flags & READONLY))
      end
      b
    end

    def initialize(size = DEFAULT_SIZE, flags = nil)
      unless @@warned
        @@warned = true
        warn("IO::Buffer is experimental and both the Ruby and C interface may change in the future!", uplevel: 1, category: :experimental) if Warning[:experimental]
      end
      raise TypeError, "not an Integer" unless size.is_a?(Integer)
      raise ArgumentError, "Size can't be negative!" if size < 0
      unless flags.nil?
        raise TypeError, "not an Integer" unless flags.is_a?(Integer)
        raise ArgumentError, "Flags can't be negative!" if flags < 0
      end
      __reset
      return if size == 0
      flags ||= size >= PAGE_SIZE ? MAPPED : INTERNAL
      raise AllocationError, "Could not allocate buffer!" if flags & (MAPPED | INTERNAL) == 0
      __setup(Mem.new(("\0" * size).b), size, flags & (INTERNAL | MAPPED | SHARED | PRIVATE | READONLY))
    end

    def initialize_copy(other)
      __reset
      s = other.get_string
      __setup(Mem.new(s), s.bytesize, s.bytesize >= PAGE_SIZE ? MAPPED : INTERNAL) if s.bytesize > 0
    end

    # -- flags -------------------------------------------------------------
    def size = @size
    def null? = @mem.nil?
    def empty? = @size == 0
    def external? = @flags & EXTERNAL != 0
    def internal? = @flags & INTERNAL != 0
    def mapped? = @flags & MAPPED != 0
    def shared? = @flags & SHARED != 0
    def private? = @flags & PRIVATE != 0
    def readonly? = @flags & READONLY != 0 || frozen?
    def locked? = @locked

    def valid?
      return true unless @source
      return true if @mem.nil? || @mem.keep
      src = @source
      src.__send__(:__mem).equal?(@mem) && @off + @size <= src.size
    end

    def to_s
      return "#<IO::Buffer 0x0000000000000000+0 NULL>" if @mem.nil? && !@source
      names = []
      names << "EXTERNAL" if external?
      names << "INTERNAL" if internal?
      names << "MAPPED" if mapped?
      names << "FILE" if @flags & FILE_ != 0
      names << "SHARED" if shared?
      names << "LOCKED" if @locked
      names << "PRIVATE" if private?
      names << "READONLY" if @flags & READONLY != 0
      names << "SLICE" if @source
      names << "INVALID" unless valid?
      addr = @mem ? @mem.addr + @off : 0
      "#<IO::Buffer 0x%016x+%d%s>" % [addr, @size, names.empty? ? "" : " " + names.join(" ")]
    end

    def inspect
      s = to_s
      if @mem && valid? && @size > 0
        s + "\n" + hexdump
      else
        s
      end
    end

    def hexdump(offset = 0, length = nil, width = 16)
      __check_valid
      length ||= @size - offset
      __range(offset, length)
      data = __read(offset, length)
      lines = []
      pos = 0
      while pos < data.bytesize
        chunk = data.byteslice(pos, width)
        hex = chunk.bytes.map { |c| "%02x " % c }.join
        asc = chunk.bytes.map { |c| c >= 0x20 && c < 0x7f ? c.chr : "." }.join
        lines << ("0x%08x  " % (offset + pos)) + hex.ljust(width * 3) + asc
        pos += width
      end
      lines.join("\n")
    end

    # -- lifecycle ---------------------------------------------------------
    def locked
      raise LockedError, "Buffer already locked!" if @locked
      @locked = true
      begin
        yield self
      ensure
        @locked = false
      end
    end

    def free
      raise LockedError, "Buffer is locked!" if @locked
      __force_free
      nil
    end

    def transfer
      raise LockedError, "Cannot transfer ownership of locked buffer!" if @locked
      b = self.class.allocate
      b.__send__(:__take, @mem, @size, @flags, @source, @off)
      @mem = nil
      @size = 0
      @flags = 0
      @off = 0
      @source = nil
      b
    end

    def resize(size)
      raise TypeError, "not an Integer" unless size.is_a?(Integer)
      raise ArgumentError, "Size can't be negative!" if size < 0
      raise LockedError, "Cannot resize locked buffer!" if @locked
      if @mem.nil?
        if size > 0
          __setup(Mem.new(("\0" * size).b), size, size >= PAGE_SIZE ? MAPPED : INTERNAL)
        end
        return self
      end
      raise AccessError, "Cannot resize external buffer!" if external? || @source
      if size == 0
        __force_free
        return self
      end
      cur = @mem.get(0, @size)
      if size < @size
        cur = cur.byteslice(0, size)
      else
        cur << ("\0" * (size - @size))
      end
      @mem.str.replace(cur)
      @size = size
      self
    end

    def clear(value = 0, offset = 0, length = nil)
      __check_writable
      length ||= @size - offset
      __range(offset, length)
      __write(offset, ((value & 0xff).chr * length).b)
      self
    end

    # -- slices / strings --------------------------------------------------
    def slice(offset = 0, length = nil)
      __check_valid
      raise TypeError, "not an Integer" unless offset.is_a?(Integer)
      raise ArgumentError, "Offset can't be negative!" if offset < 0
      raise ArgumentError, "The given offset is bigger than the buffer size!" if offset > @size
      length ||= @size - offset
      raise ArgumentError, "Length can't be negative!" if length < 0
      raise ArgumentError, "Specified offset+length is bigger than the buffer size!" if offset + length > @size
      b = self.class.allocate
      root = @source || self
      b.__send__(:__take, @mem, length, (@flags & (EXTERNAL | SHARED | PRIVATE | READONLY)) | (frozen? ? READONLY : 0), root, @off + offset)
      b
    end

    def get_string(offset = 0, length = nil, encoding = Encoding::BINARY)
      __check_valid
      __offset(offset)
      length ||= @size - offset
      raise ArgumentError, "Specified offset+length is bigger than the buffer size!" if offset + length > @size
      __read(offset, length).force_encoding(encoding)
    end

    def set_string(string, offset = 0, length = nil, source_offset = 0)
      string = String.try_convert(string) || raise(TypeError, "no implicit conversion of #{string.class} into String")
      __check_writable
      __offset(offset)
      length ||= string.bytesize - source_offset
      raise ArgumentError, "Specified offset+length is bigger than the buffer size!" if offset + length > @size
      raise ArgumentError, "Specified source offset+length is bigger than the source size!" if source_offset + length > string.bytesize
      __write(offset, string.byteslice(source_offset, length).b)
      length
    end

    def copy(source, offset = 0, length = nil, source_offset = 0)
      raise TypeError, "wrong argument type #{__tname(source)} (expected IO::Buffer)" unless source.is_a?(Buffer)
      set_string(source.get_string, offset, length, source_offset)
    end

    def <=>(other)
      return nil unless other.is_a?(Buffer)
      a = get_string
      b = other.get_string
      a <=> b
    end

    # -- typed values ------------------------------------------------------
    def get_value(type, offset)
      t = __type(type)
      __check_valid
      raise ArgumentError, "Type extends beyond end of buffer! (offset=#{offset} > size=#{@size})" if offset < 0 || offset + t[0] > @size
      __read(offset, t[0]).unpack1(t[1])
    end

    def set_value(type, offset, value)
      t = __type(type)
      __check_writable
      raise ArgumentError, "Type extends beyond end of buffer! (offset=#{offset} > size=#{@size})" if offset < 0 || offset + t[0] > @size
      if t[1] =~ /[eEgG]/
        bytes = [Float(value)].pack(t[2])
      else
        v = value.is_a?(Integer) ? value : Integer(value.is_a?(Float) ? value.truncate : value)
        bytes = [v & ((1 << (t[0] * 8)) - 1)].pack(t[2])
      end
      __write(offset, bytes)
      offset + t[0]
    end

    def get_values(types, offset)
      raise ArgumentError, "Argument buffer_types should be an array!" unless types.is_a?(Array)
      types.map { |ty| v = get_value(ty, offset); offset += TYPES[ty][0]; v }
    end

    def set_values(types, offset, values)
      raise ArgumentError, "Argument buffer_types should be an array!" unless types.is_a?(Array)
      raise ArgumentError, "Argument values should be an array!" unless values.is_a?(Array)
      raise ArgumentError, "Argument buffer_types and values should have the same length!" unless types.size == values.size
      types.each_with_index { |ty, i| offset = set_value(ty, offset, values[i]) }
      offset
    end

    def each(type = :U8, offset = 0, count = nil)
      return to_enum(:each, type, offset, count) unless block_given?
      t = __type(type)
      count ||= (@size - offset) / t[0]
      count.times do
        yield offset, get_value(type, offset)
        offset += t[0]
      end
      self
    end

    def values(type = :U8, offset = 0, count = nil)
      t = __type(type)
      count ||= (@size - offset) / t[0]
      out = []
      count.times { out << get_value(type, offset); offset += t[0] }
      out
    end

    def each_byte(offset = 0, count = nil)
      return to_enum(:each_byte, offset, count) unless block_given?
      count ||= @size - offset
      get_string(offset, count).each_byte { |b| yield b }
      self
    end

    # -- bitwise -----------------------------------------------------------
    def &(mask) = __binop(mask) { |a, b| a & b }
    def |(mask) = __binop(mask) { |a, b| a | b }
    def ^(mask) = __binop(mask) { |a, b| a ^ b }

    def ~
      s = get_string.bytes.map { |c| ~c & 0xff }.pack("C*")
      __new_internal(s)
    end

    def and!(mask) = __binop!(mask) { |a, b| a & b }
    def or!(mask) = __binop!(mask) { |a, b| a | b }
    def xor!(mask) = __binop!(mask) { |a, b| a ^ b }

    def not!
      __check_writable
      __write(0, get_string.bytes.map { |c| ~c & 0xff }.pack("C*"))
      self
    end

    # -- IO ----------------------------------------------------------------
    def read(io, length = nil, offset = 0)
      __check_writable
      length = @size - offset if length.nil? || length == 0
      __range(offset, length)
      s = io.read(length)
      return 0 if s.nil?
      __write(offset, s.b)
      s.bytesize
    end

    def pread(io, from, length = nil, offset = 0)
      __check_writable
      length = @size - offset if length.nil? || length == 0
      __range(offset, length)
      s = begin
        io.pread(length, from)
      rescue EOFError
        return 0
      end
      __write(offset, s.b)
      s.bytesize
    end

    def write(io, length = nil, offset = 0)
      __check_valid
      length = @size - offset if length.nil? || length == 0
      __range(offset, length)
      io.write(__read(offset, length))
    end

    def pwrite(io, from, length = nil, offset = 0)
      __check_valid
      length = @size - offset if length.nil? || length == 0
      __range(offset, length)
      io.pwrite(__read(offset, length), from)
    end

    private

    def __reset
      @mem = nil
      @size = 0
      @flags = 0
      @off = 0
      @source = nil
      @locked = false
    end

    def __setup(mem, size, flags)
      @mem = mem
      @size = size
      @flags = flags
      @off = 0
      @source = nil
      @locked = false
    end

    def __take(mem, size, flags, source, off)
      @mem = mem
      @size = size
      @flags = flags
      @source = source
      @off = off
      @locked = false
    end

    def __mem = @mem

    def __force_free
      @mem.close if @mem && !@source && @mem.io
      @mem = nil
      @size = 0
      @flags = 0
      @off = 0
      @source = nil
      @locked = false
    end

    def __tname(v)
      v.nil? ? "nil" : v == true ? "true" : v == false ? "false" : v.class.to_s
    end

    def __type(type)
      TYPES[type] or raise ArgumentError, "Invalid type name!"
    end

    def __check_valid
      raise InvalidatedError, "Buffer has been invalidated!" unless valid?
    end

    def __check_writable
      __check_valid
      raise AccessError, "Buffer is not writable!" if readonly?
    end

    def __offset(offset)
      raise TypeError, "not an Integer" unless offset.is_a?(Integer)
      raise ArgumentError, "Offset can't be negative!" if offset < 0
      raise ArgumentError, "The given offset is bigger than the buffer size!" if offset > @size
    end

    def __range(offset, length)
      __offset(offset)
      raise ArgumentError, "Length can't be negative!" if length < 0
      raise ArgumentError, "Specified offset+length is bigger than the buffer size!" if offset + length > @size
    end

    def __read(offset, length)
      return "".b if @mem.nil? || length == 0
      @mem.get(@off + offset, length)
    end

    def __write(offset, bytes)
      return if bytes.empty?
      @mem.put(@off + offset, bytes)
    end

    def __new_internal(s)
      b = self.class.allocate
      b.__send__(:__reset)
      b.__send__(:__setup, Mem.new(s.b), s.bytesize, INTERNAL) if s.bytesize > 0
      b
    end

    def __mask_bytes(mask)
      raise TypeError, "wrong argument type #{__tname(mask)} (expected IO::Buffer)" unless mask.is_a?(Buffer)
      raise MaskError, "Zero-length mask given!" if mask.size == 0
      mask.get_string.bytes
    end

    def __binop(mask)
      m = __mask_bytes(mask)
      n = m.size
      i = -1
      s = get_string.bytes.map { |c| i += 1; yield(c, m[i % n]) }.pack("C*")
      __new_internal(s)
    end

    def __binop!(mask)
      m = __mask_bytes(mask)
      __check_writable
      if @mem && mask.__send__(:__mem).equal?(@mem) && @size > 0
        a0 = @off
        b0 = mask.__send__(:__off)
        raise MaskError, "Mask overlaps source buffer!" if a0 < b0 + mask.size && b0 < a0 + @size
      end
      n = m.size
      i = -1
      __write(0, get_string.bytes.map { |c| i += 1; yield(c, m[i % n]) }.pack("C*"))
      self
    end

    def __off = @off
  end
end
