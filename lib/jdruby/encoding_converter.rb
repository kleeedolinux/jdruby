# frozen_string_literal: false
# Encoding::Converter (CRuby transcode.c semantics) on top of String#encode.
# Input is decoded one character at a time with per-encoding byte rules so that
# invalid / incomplete / undefined input is reported exactly like CRuby
# (error bytes + read-again bytes, step encodings of the conversion path).
class Encoding
  # Error accessors are installed with the Encoding subclasses at startup.
  class Converter
    INVALID_MASK = 0x0f
    INVALID_REPLACE = 0x02
    UNDEF_MASK = 0xf0
    UNDEF_REPLACE = 0x20
    UNDEF_HEX_CHARREF = 0x30
    UNIVERSAL_NEWLINE_DECORATOR = 0x100
    CRLF_NEWLINE_DECORATOR = 0x1000
    CR_NEWLINE_DECORATOR = 0x2000
    LF_NEWLINE_DECORATOR = 0x4000
    XML_TEXT_DECORATOR = 0x8000
    XML_ATTR_CONTENT_DECORATOR = 0x10000
    PARTIAL_INPUT = 0x20000
    AFTER_OUTPUT = 0x40000
    XML_ATTR_QUOTE_DECORATOR = 0x100000

    DIRECT = [%w[EUC-JP Shift_JIS], %w[Shift_JIS EUC-JP], %w[EUC-JP Windows-31J], %w[Windows-31J EUC-JP],
              %w[US-ASCII UTF-8], %w[UTF-8 US-ASCII]].freeze
    private_constant :DIRECT
    # Next conversion step on the route to UTF-8. The reverse route uses
    # the same intermediate encodings in the opposite order.
    VIA = {
      "IBM037" => "ISO-8859-1",
      "ISO-2022-JP" => "stateless-ISO-2022-JP",
      "stateless-ISO-2022-JP" => "EUC-JP",
      "CP50220" => "CP51932",
      "CP50221" => "CP51932",
      "SJIS-DoCoMo" => "UTF8-DoCoMo",
      "SJIS-KDDI" => "UTF8-KDDI",
      "SJIS-SoftBank" => "UTF8-SoftBank",
      "ISO-2022-JP-KDDI" => "stateless-ISO-2022-JP-KDDI",
      "stateless-ISO-2022-JP-KDDI" => "UTF8-KDDI"
    }.transform_values(&:freeze).freeze
    private_constant :VIA

    def self.__enc(e, raw = false)
      return e if e.is_a?(Encoding)
      e = e.to_str unless e.is_a?(String)
      raise TypeError, "no implicit conversion of #{e.class} into String" unless e.is_a?(String)
      return nil if e.empty?
      Encoding.find(e)
    end

    def self.asciicompat_encoding(enc)
      e = begin
        __enc(enc)
      rescue ArgumentError
        nil
      end
      return nil if e.nil? || e.ascii_compatible?
      n = e.name
      return Encoding::UTF_8 if n.start_with?("UTF-16", "UTF-32")
      Encoding.find(VIA[n]) if VIA.key?(n)
    end

    def self.__flags(opts)
      f = 0
      case opts[:invalid]
      when :replace then f |= INVALID_REPLACE
      end
      case opts[:undef]
      when :replace then f |= UNDEF_REPLACE
      end
      f |= UNIVERSAL_NEWLINE_DECORATOR if opts[:universal_newline]
      f |= CRLF_NEWLINE_DECORATOR if opts[:crlf_newline]
      f |= CR_NEWLINE_DECORATOR if opts[:cr_newline]
      f |= LF_NEWLINE_DECORATOR if opts[:lf_newline]
      case opts[:newline]
      when :universal then f |= UNIVERSAL_NEWLINE_DECORATOR
      when :crlf then f |= CRLF_NEWLINE_DECORATOR
      when :cr then f |= CR_NEWLINE_DECORATOR
      when :lf then f |= LF_NEWLINE_DECORATOR
      end
      case opts[:xml]
      when :text then f |= XML_TEXT_DECORATOR | UNDEF_HEX_CHARREF
      when :attr then f |= XML_ATTR_CONTENT_DECORATOR | XML_ATTR_QUOTE_DECORATOR | UNDEF_HEX_CHARREF
      when nil then nil
      else raise ArgumentError, "unexpected value for xml option: #{opts[:xml].inspect}"
      end
      f
    end

    def self.__steps(se, de, sname, dname)
      return [] if se.nil? && de.nil?
      if se.nil? || de.nil? || se == de ||
         !Encoding.send(:__converter_available?, se) || !Encoding.send(:__converter_available?, de)
        raise ConverterNotFoundError, "code converter not found (#{sname} to #{dname})"
      end
      left, right = [se], [de]
      [left, right].each do |route|
        while VIA.key?(route.last.name)
          route << Encoding.find(VIA.fetch(route.last.name))
        end
      end
      if left.last == right.last
        while left.size > 1 && right.size > 1 && left[-2] == right[-2]
          left.pop
          right.pop
        end
        right.pop
      elsif left.last != Encoding::UTF_8 && right.last != Encoding::UTF_8 &&
            !DIRECT.include?([left.last.name, right.last.name])
        left << Encoding::UTF_8
      end
      (left + right.reverse).each_cons(2).to_a
    end

    def self.__path(steps, flags)
      pre = []
      post = []
      pre << "universal_newline" if flags & UNIVERSAL_NEWLINE_DECORATOR != 0
      post << "xml_text_escape" if flags & XML_TEXT_DECORATOR != 0
      post << "xml_attr_content_escape" if flags & XML_ATTR_CONTENT_DECORATOR != 0
      post << "xml_attr_quote" if flags & XML_ATTR_QUOTE_DECORATOR != 0
      post << "crlf_newline" if flags & CRLF_NEWLINE_DECORATOR != 0
      post << "cr_newline" if flags & CR_NEWLINE_DECORATOR != 0
      post << "lf_newline" if flags & LF_NEWLINE_DECORATOR != 0
      return pre + post if steps.empty?
      path = steps.dup
      if steps.first[0].ascii_compatible?
        path = pre + path
      else
        path.insert(1, *pre)
      end
      if steps.last[1].ascii_compatible?
        path + post
      else
        path.insert(path.size - 1, *post)
      end
    end

    def self.search_convpath(src, dst, **opts)
      sn = src.is_a?(Encoding) ? src.name : src.to_str
      dn = dst.is_a?(Encoding) ? dst.name : dst.to_str
      se = (__enc(sn) rescue nil)
      de = (__enc(dn) rescue nil)
      raise ConverterNotFoundError, "code converter not found (#{sn} to #{dn})" if (se.nil? && !sn.empty?) || (de.nil? && !dn.empty?)
      __path(__steps(se, de, se ? se.name : sn, de ? de.name : dn), __flags(opts))
    end

    def initialize(src, dst, flags = nil, **opts)
      sn = src.is_a?(Encoding) ? src.name : (src.is_a?(String) ? src : src.to_str)
      dn = dst.is_a?(Encoding) ? dst.name : (dst.is_a?(String) ? dst : dst.to_str)
      @se = (self.class.__enc(sn) rescue :bad)
      @de = (self.class.__enc(dn) rescue :bad)
      raise ConverterNotFoundError, "code converter not found (#{sn} to #{dn})" if @se == :bad || @de == :bad
      if flags.is_a?(Hash)
        opts = flags.merge(opts)
        flags = nil
      end
      @flags = flags.nil? ? self.class.__flags(opts) : Integer(flags)
      @steps = self.class.__steps(@se, @de, @se ? @se.name : sn, @de ? @de.name : dn)
      if opts.key?(:replace) && !opts[:replace].nil?
        r = opts[:replace]
        r = r.to_str if !r.is_a?(String) && r.respond_to?(:to_str)
        raise TypeError, "no implicit conversion of #{r.class} into String" unless r.is_a?(String)
        @replacement = r
      else
        @replacement = __default_replacement
      end
      @readagain = "".b
      @partial = "".b
      @pending = "".b
      @errinfo = [:source_buffer_empty, nil, nil, nil, nil]
      @stash = nil
      @iso_kanji = false
      @iso_input_kanji = false
      @source_unit = @se
      @destination_unit = @de
      @quote_open = false
      @cr = false
      @finished = false
    end

    def source_encoding = @se
    def destination_encoding = @de
    def replacement = @replacement

    def replacement=(str)
      raise TypeError, "no implicit conversion of #{str.class} into String" unless str.is_a?(String)
      str.encode(@de) if @de && @de != Encoding::BINARY && str.encoding != @de
      @replacement = str
    end

    def convpath = self.class.__path(@steps, @flags)

    def inspect
      decos = convpath.grep(String)
      if @steps.empty?
        "#<#{self.class}: #{decos.join(' ')}>"
      else
        s = "#<#{self.class}: #{@se.name} to #{@de.name}"
        s << " with #{decos.join(',')}" unless decos.empty?
        s + ">"
      end
    end

    def ==(other)
      other.is_a?(Converter) && other.source_encoding == @se && other.destination_encoding == @de &&
        other.convpath == convpath && other.replacement == @replacement && other.primitive_errinfo == primitive_errinfo
    end

    def primitive_errinfo = @errinfo.dup

    def last_error
      st, sn, dn, eb, ra = @errinfo
      case st
      when :invalid_byte_sequence, :incomplete_input
        __invalid_error(st, sn, dn, eb, ra)
      when :undefined_conversion
        __undef_error(sn, dn, eb)
      end
    end

    def putback(n = nil)
      n = n.nil? ? @readagain.bytesize : [Integer(n), @readagain.bytesize].min
      s = @readagain.byteslice(@readagain.bytesize - n, n)
      @readagain = @readagain.byteslice(0, @readagain.bytesize - n)
      s.force_encoding(@se || Encoding::BINARY)
    end

    def insert_output(str)
      s = @de && @de != Encoding::BINARY ? str.encode(@de) : str
      @pending = s.b + @pending
      nil
    end

    def convert(str)
      raise ArgumentError, "convert called after finish" if @finished
      str = str.to_str unless str.is_a?(String)
      src = str.dup
      dst = +""
      loop do
        r = primitive_convert(src, dst, nil, nil, PARTIAL_INPUT)
        case r
        when :source_buffer_empty, :finished then break
        when :destination_buffer_full, :after_output then next
        else raise last_error
        end
      end
      dst
    end

    def finish
      dst = +""
      if @finished
        dst.force_encoding(@de || Encoding::BINARY)
        return dst
      end
      loop do
        r = primitive_convert(+"", dst, nil, nil, 0)
        case r
        when :finished then break
        when :destination_buffer_full, :after_output then next
        else
          @finished = true
          raise last_error
        end
      end
      @finished = true
      dst
    end

    def primitive_convert(src, dst, dst_off = nil, dst_size = nil, opt = nil, **kw)
      raise FrozenError.new("can't modify frozen String: #{dst.inspect}", receiver: dst) if dst.frozen?
      opt = kw if opt.nil? && !kw.empty?
      flags = case opt
              when nil then 0
              when Integer then opt
              when Hash then (opt[:partial_input] ? PARTIAL_INPUT : 0) | (opt[:after_output] ? AFTER_OUTPUT : 0)
              else Integer(opt)
              end
      partial = flags & PARTIAL_INPUT != 0
      after = flags & AFTER_OUTPUT != 0
      dst_off = dst_off.nil? ? dst.bytesize : (dst_off.is_a?(Integer) ? dst_off : dst_off.to_int)
      dst_size = dst_size.nil? ? nil : (dst_size.is_a?(Integer) ? dst_size : dst_size.to_int)
      raise ArgumentError, "negative output offset" if dst_off < 0
      raise ArgumentError, "output offset too big" if dst_off > dst.bytesize
      raise ArgumentError, "negative bytesize" if dst_size && dst_size < 0
      # a previous call stopped with a full destination and an error pending:
      # drain the output first, then report that error
      result = @stash ? nil : __convert_into(src, partial, after)
      out = @pending
      head = dst.b.byteslice(0, dst_off)
      if dst_size && out.bytesize > dst_size
        take = out.byteslice(0, dst_size)
        @pending = out.byteslice(dst_size, out.bytesize - dst_size)
        @stash ||= [result, @errinfo] if result && result != :source_buffer_empty && result != :finished
        dst.replace(head << take)
        dst.force_encoding(@de || dst.encoding)
        @errinfo = [:destination_buffer_full, nil, nil, nil, nil]
        return :destination_buffer_full
      end
      @pending = "".b
      dst.replace(head << out)
      dst.force_encoding(@de) if @de
      if result.nil?
        result, @errinfo = @stash
        @stash = nil
      end
      result
    end

    private

    def __default_replacement
      if @de.nil? || @de.name.start_with?("UTF-") || @de.name == "CESU-8"
        @de.nil? ? "?".encode("US-ASCII") : "�"
      else
        "?".encode("US-ASCII")
      end
    end

    def __emit(s)
      @pending << s.b
    end

    # Converts as much of @readagain + @partial + src as possible into @pending.
    def __convert_into(src, partial, after)
      buf = @readagain + @partial
      @readagain = "".b
      @partial = "".b
      buf << src.b if src
      senc = src ? src.encoding : nil
      pos = 0
      n = buf.bytesize
      result = nil
      while true
        if pos >= n
          if partial
            result = :source_buffer_empty
          else
            __tail
            result = :finished
          end
          break
        end
        kind, a, b = __decode(buf, pos, @source_unit)
        if kind == :skip
          pos += a
          next
        elsif kind == :incomplete
          if partial
            @partial = buf.byteslice(pos, n - pos)
            pos = n
            result = :source_buffer_empty
          elsif @flags & INVALID_MASK == INVALID_REPLACE
            __emit(__repl)
            pos = n
            next
          else
            @errinfo = [:incomplete_input, @steps[0][0].name, @steps[0][1].name, buf.byteslice(pos, n - pos), "".b]
            pos = n
            result = :incomplete_input
          end
          break
        elsif kind == :invalid
          if @flags & INVALID_MASK == INVALID_REPLACE
            __emit(__repl)
            pos += a
            next
          end
          @errinfo = [:invalid_byte_sequence, @steps[0][0].name, @steps[0][1].name, buf.byteslice(pos, a), buf.byteslice(pos + a, b)]
          @readagain = buf.byteslice(pos + a, b)
          pos += a + b
          result = :invalid_byte_sequence
          break
        end
        ch = buf.byteslice(pos, a)
        pos += a
        r = __char(ch)
        if r.is_a?(Array)
          if @flags & UNDEF_MASK == UNDEF_REPLACE
            __emit(__repl)
            next
          end
          @errinfo = r
          result = :undefined_conversion
          break
        end
        __emit(r)
        if after && !r.empty?
          result = :after_output
          break
        end
      end
      if src
        rest = buf.byteslice(pos, n - pos)
        rest = "".b if pos >= n
        src.replace(rest)
        src.force_encoding(senc) if senc
      end
      @errinfo = [result, nil, nil, nil, nil] unless %i[invalid_byte_sequence undefined_conversion incomplete_input].include?(result)
      result
    end

    def __tail
      if @iso_kanji
        __emit("\e(B")
        @iso_kanji = false
      end
      if @quote_open
        __emit("\"")
        @quote_open = false
      end
    end

    def __repl
      return @replacement.b if @de.nil? || @de == Encoding::BINARY
      if @de.name == "ISO-2022-JP" || @de == Encoding::UTF_16 || @de == Encoding::UTF_32
        @replacement.encode(Encoding::UTF_8).each_char.map { |c| __enc_char(c, @de) || "?".b }.join.b
      else
        @replacement.encode(@de).b
      end
    rescue EncodingError
      "?".b
    end

    # One source character (bytes in the source encoding) -> output bytes or an errinfo Array.
    def __char(ch)
      return __decorate_out(__decorate_in(ch)) if @steps.empty?
      s0, d0 = @steps[0]
      u = __to_utf8(ch, @source_unit)
      return [:undefined_conversion, __label(s0), __label(d0), ch, "".b] if u.nil?
      u = __decorate_in(u)
      __from_utf8(u, @de, @steps.last.first)
    end

    def __to_utf8(ch, enc)
      if enc.name == "ISO-2022-JP"
        return ch.dup.force_encoding(Encoding::UTF_8) unless @iso_input_kanji
        ch = [ch.getbyte(0) | 0x80, ch.getbyte(1) | 0x80].pack("CC")
        enc = Encoding::EUC_JP
      end
      return ch.dup.force_encoding(Encoding::UTF_8) if enc == Encoding::UTF_8 || enc.name == "UTF8-MAC"
      return ch.dup.force_encoding(Encoding::UTF_8) if ch.bytesize == 1 && ch.getbyte(0) < 0x80 && enc.ascii_compatible?
      ch.dup.force_encoding(enc).encode(Encoding::UTF_8)
    rescue EncodingError
      nil
    end

    # u: UTF-8 string (possibly several chars after decoration); step_src: encoding named in errors.
    def __from_utf8(u, de, step_src)
      out = "".b
      u.force_encoding(Encoding::UTF_8).each_char do |c|
        c = __xml(c)
        c.each_char do |cc|
          piece = __enc_char(cc, de)
          if piece.nil?
            if @flags & UNDEF_MASK == UNDEF_HEX_CHARREF
              piece = __enc_char("&#x%X;" % cc.ord, de) || "".b
            elsif @flags & UNDEF_MASK == UNDEF_REPLACE
              piece = __repl
            else
              @pending << out
              if de.name == "ISO-2022-JP" || de.name == "stateless-ISO-2022-JP"
                begin
                  failed = cc.encode(Encoding::EUC_JP).b
                  return [:undefined_conversion, "EUC-JP", "stateless-ISO-2022-JP", failed, "".b]
                rescue Encoding::UndefinedConversionError
                  return [:undefined_conversion, "UTF-8", "EUC-JP", cc.b, "".b]
                end
              end
              target = de.name == "IBM037" ? "ISO-8859-1" : __label(de)
              return [:undefined_conversion, @steps.size == 1 ? __label(step_src) : "UTF-8", target, cc.b, "".b]
            end
          end
          out << __decorate_out(piece)
        end
      end
      out
    end

    def __enc_char(c, de)
      return c.b if de == Encoding::UTF_8 || de.name == "UTF8-MAC"
      return c.b if de == Encoding::BINARY && c.ascii_only?
      if de.name == "ISO-2022-JP"
        return __iso2022(c)
      end
      if @destination_unit == Encoding::UTF_16 || @destination_unit == Encoding::UTF_32
        first = c.encode(@destination_unit).b
        @destination_unit = @destination_unit == Encoding::UTF_16 ? Encoding::UTF_16BE : Encoding::UTF_32BE
        return first
      end
      c.encode(@destination_unit).b
    rescue EncodingError
      nil
    end

    def __iso2022(c)
      if c.ascii_only?
        if @iso_kanji
          @iso_kanji = false
          return "\e(B#{c}".b
        end
        return c.b
      end
      e = c.encode(Encoding::EUC_JP).b
      return nil unless e.bytesize == 2 && e.getbyte(0) >= 0xa1
      j = [e.getbyte(0) & 0x7f, e.getbyte(1) & 0x7f].pack("C*")
      if @iso_kanji
        j
      else
        @iso_kanji = true
        "\e$B".b + j
      end
    end

    def __decorate_in(u)
      return u if @flags & UNIVERSAL_NEWLINE_DECORATOR == 0
      if @cr
        @cr = false
        return "".b.force_encoding(u.encoding) if u == "\n"
      end
      if u == "\r"
        @cr = true
        return "\n".dup.force_encoding(u.encoding)
      end
      u
    end

    def __xml(c)
      if @flags & (XML_TEXT_DECORATOR | XML_ATTR_CONTENT_DECORATOR) != 0
        c = case c
            when "&" then "&amp;"
            when "<" then "&lt;"
            when ">" then "&gt;"
            when "\"" then @flags & XML_ATTR_CONTENT_DECORATOR != 0 ? "&quot;" : c
            else c
            end
      end
      if @flags & XML_ATTR_QUOTE_DECORATOR != 0 && !@quote_open
        @quote_open = true
        @quoted = true
        c = "\"" + c
      end
      c
    end

    def __decorate_out(piece)
      if @flags & CRLF_NEWLINE_DECORATOR != 0
        piece = piece.b.gsub("\n".b, "\r\n".b)
      elsif @flags & CR_NEWLINE_DECORATOR != 0
        piece = piece.b.gsub("\n".b, "\r".b)
      end
      piece
    end

    def __invalid_error(st, sn, dn, eb, ra)
      msg = if st == :incomplete_input
              "incomplete #{eb.b.inspect} on #{sn}"
            elsif ra && !ra.empty?
              "#{eb.b.inspect} followed by #{ra.b.inspect} on #{sn}"
            else
              "#{eb.b.inspect} on #{sn}"
            end
      e = InvalidByteSequenceError.new(msg)
      e.instance_variable_set(:@source_encoding_name, sn.b)
      e.instance_variable_set(:@destination_encoding_name, dn.b)
      e.instance_variable_set(:@error_bytes, eb.b)
      e.instance_variable_set(:@readagain_bytes, ra.b) if ra && !ra.empty?
      e.instance_variable_set(:@incomplete_input, st == :incomplete_input)
      e
    end

    def __label(enc)
      n = enc.name
      n.start_with?("Windows-125", "mac") ? n.upcase : n
    end

    def __undef_error(sn, dn, eb)
      se = (Encoding.find(sn) rescue Encoding::BINARY)
      ch = eb.dup.force_encoding(se)
      what = se == Encoding::UTF_8 ? "U+%04X" % ch.ord : eb.b.inspect
      msg = if @steps.size == 1
              "#{what} from #{sn} to #{dn}"
            else
              path = [@steps[0][0]] + @steps.map(&:last)
              "#{what} to #{dn} in conversion from #{path.map { |enc| __label(enc) }.join(' to ')}"
            end
      e = UndefinedConversionError.new(msg)
      e.instance_variable_set(:@source_encoding_name, sn.b)
      e.instance_variable_set(:@destination_encoding_name, dn.b)
      e.instance_variable_set(:@error_char, ch)
      e
    end

    # -- decoding: [:ok, len] | [:invalid, errlen, readagain] | [:incomplete] --
    def __decode(buf, pos, enc)
      b0 = buf.getbyte(pos)
      return [:ok, 1] if enc.nil?
      n = buf.bytesize - pos
      name = enc.name
      case name
      when "ISO-2022-JP"
        if b0 == 0x1b
          return [:incomplete] if n == 1
          shift = buf.getbyte(pos + 1)
          return [:invalid, 1, 1] unless shift == 0x24 || shift == 0x28
          return [:incomplete] if n == 2
          suffix = buf.getbyte(pos + 2)
          return [:invalid, 2, 1] unless suffix == 0x42 || suffix == (shift == 0x24 ? 0x40 : 0x4a)
          @iso_input_kanji = shift == 0x24
          return [:skip, 3]
        end
        if @iso_input_kanji
          return [:invalid, 1, 0] unless b0.between?(0x21, 0x7e)
          __trail(buf, pos, n, 1, 0x21..0x7e)
        else
          b0 < 0x80 && b0 != 0x0e && b0 != 0x0f ? [:ok, 1] : [:invalid, 1, 0]
        end
      when "stateless-ISO-2022-JP"
        return [:ok, 1] if b0 < 0x80
        return [:invalid, 1, 0] unless b0 == 0x90 || b0 == 0x92
        __trail(buf, pos, n, 2, 0xa1..0xfe)
      when "UTF-8", "UTF8-MAC"
        __utf8(buf, pos, n, b0)
      when "CESU-8"
        return [:invalid, 1, 0] if b0 >= 0xf0
        if b0 == 0xed && n >= 2 && buf.getbyte(pos + 1).between?(0xa0, 0xaf)
          [0x80..0xbf, 0xed..0xed, 0xb0..0xbf, 0x80..0xbf].each_with_index do |allowed, idx|
            i = idx + 2
            return [:incomplete] if n <= i
            return [:invalid, i, 1] unless allowed.cover?(buf.getbyte(pos + i))
          end
          return [:ok, 6]
        end
        __utf8(buf, pos, n, b0)
      when "UTF-16", "UTF-32"
        width = name == "UTF-16" ? 2 : 4
        return [:incomplete] if n < width
        bom = buf.byteslice(pos, width)
        @source_unit = case bom
                       when "\xfe\xff".b then Encoding::UTF_16BE
                       when "\xff\xfe".b then Encoding::UTF_16LE
                       when "\x00\x00\xfe\xff".b then Encoding::UTF_32BE
                       when "\xff\xfe\x00\x00".b then Encoding::UTF_32LE
                       else return [:invalid, width, 0]
                       end
        [:skip, width]
      when "UTF-16LE", "UTF-16BE"
        __utf16(buf, pos, n, name == "UTF-16LE")
      when "UTF-32LE", "UTF-32BE"
        return [:incomplete] if n < 4
        v = buf.byteslice(pos, 4).unpack1(name == "UTF-32LE" ? "L<" : "L>")
        v > 0x10ffff || (0xd800..0xdfff).cover?(v) ? [:invalid, 4, 0] : [:ok, 4]
      when "ASCII-8BIT"
        [:ok, 1]
      when "US-ASCII"
        b0 < 0x80 ? [:ok, 1] : [:invalid, 1, 0]
      when "EUC-JP", "eucJP-ms", "CP51932", "EUC-JIS-2004"
        return [:ok, 1] if b0 < 0x80
        if b0 == 0x8e
          __trail(buf, pos, n, 1, 0xa1..0xdf)
        elsif b0 == 0x8f
          __trail(buf, pos, n, 2, 0xa1..0xfe)
        elsif (0xa1..0xfe).cover?(b0)
          __trail(buf, pos, n, 1, 0xa1..0xfe)
        else
          [:invalid, 1, 0]
        end
      when "Shift_JIS", "Windows-31J", "SJIS-DoCoMo", "SJIS-KDDI", "SJIS-SoftBank"
        return [:ok, 1] if b0 < 0x80 || (0xa1..0xdf).cover?(b0)
        if (0x81..0x9f).cover?(b0) || (0xe0..0xfc).cover?(b0)
          return [:incomplete] if n < 2
          t = buf.getbyte(pos + 1)
          (0x40..0x7e).cover?(t) || (0x80..0xfc).cover?(t) ? [:ok, 2] : [:invalid, 1, 1]
        else
          [:invalid, 1, 0]
        end
      when "Big5", "Big5-HKSCS", "Big5-UAO", "CP950", "CP951", "GBK", "CP936", "EUC-KR", "CP949", "EUC-TW", "GB2312", "GB18030"
        return [:ok, 1] if b0 < 0x80
        return [:invalid, 1, 0] unless (0x81..0xfe).cover?(b0)
        return [:incomplete] if n < 2
        t = buf.getbyte(pos + 1)
        (0x40..0x7e).cover?(t) || (0xa1..0xfe).cover?(t) || (name.start_with?("GB") || name == "CP936") && (0x80..0xa0).cover?(t) ? [:ok, 2] : [:invalid, 1, 1]
      else
        if enc.ascii_compatible? && b0 < 0x80
          [:ok, 1]
        else
          1.upto([4, n].min) do |l|
            s = buf.byteslice(pos, l).force_encoding(enc)
            return [:ok, l] if s.valid_encoding? && s.length == 1
          end
          n < 4 && !enc.name.match?(/ISO-8859|Windows-125|KOI8|IBM|CP8|mac/) ? [:incomplete] : [:invalid, 1, 0]
        end
      end
    end

    def __trail(buf, pos, n, cnt, range)
      1.upto(cnt) do |i|
        return [:incomplete] if i >= n
        return [:invalid, i, 1] unless range.cover?(buf.getbyte(pos + i))
      end
      [:ok, cnt + 1]
    end

    def __utf8(buf, pos, n, b0)
      return [:ok, 1] if b0 < 0x80
      need, lo, hi = if b0 >= 0xc2 && b0 <= 0xdf then [1, 0x80, 0xbf]
                     elsif b0 == 0xe0 then [2, 0xa0, 0xbf]
                     elsif b0 == 0xed then [2, 0x80, 0x9f]
                     elsif b0 >= 0xe1 && b0 <= 0xef then [2, 0x80, 0xbf]
                     elsif b0 == 0xf0 then [3, 0x90, 0xbf]
                     elsif b0 == 0xf4 then [3, 0x80, 0x8f]
                     elsif b0 >= 0xf1 && b0 <= 0xf3 then [3, 0x80, 0xbf]
                     else return [:invalid, 1, 0]
                     end
      1.upto(need) do |i|
        return [:incomplete] if i >= n
        c = buf.getbyte(pos + i)
        ok = i == 1 ? (lo..hi).cover?(c) : (0x80..0xbf).cover?(c)
        return [:invalid, i, 1] unless ok
      end
      [:ok, need + 1]
    end

    def __utf16(buf, pos, n, le)
      return [:incomplete] if n < 2
      u = buf.byteslice(pos, 2).unpack1(le ? "v" : "n")
      return [:ok, 2] unless (0xd800..0xdfff).cover?(u)
      return [:invalid, 2, 0] if u >= 0xdc00
      return [:incomplete] if n < 4
      w = buf.byteslice(pos + 2, 2).unpack1(le ? "v" : "n")
      (0xdc00..0xdfff).cover?(w) ? [:ok, 4] : [:invalid, 2, 2]
    end
  end
end
