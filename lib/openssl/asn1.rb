# frozen_string_literal: true
# jdruby: OpenSSL::BN (over Integer) and OpenSSL::ASN1 (DER encoder/decoder) in Ruby,
# API of CRuby's ext/openssl ossl_bn.c / ossl_asn1.c.
module OpenSSL
  class BNError < OpenSSLError; end

  class BN
    include Comparable

    def self.rand(bits, fill = 0, odd = false)
      n = Integer.from_bn_bytes(JDPK.random((bits + 7) / 8)) & ((1 << bits) - 1)
      n |= 1 << (bits - 1) if bits > 0 && fill >= 0
      n |= 1 << (bits - 2) if bits > 1 && fill > 0
      n |= 1 if odd
      new(n)
    end

    def self.rand_range(r) = new(Integer.from_bn_bytes(JDPK.random(r.to_i.bit_length / 8 + 8)) % r.to_i)
    def self.generate_prime(bits, safe = false, add = nil, rem = nil) = new(JDPK.prime(bits))
    class << self
      alias pseudo_rand rand
      alias pseudo_rand_range rand_range
    end

    def initialize(v, base = 10)
      @v = case v
           when BN then v.to_i
           when ::Integer then v
           when String
             case base
             when 10 then Integer(v, 10)
             when 16 then v.empty? ? 0 : Integer(v, 16)
             when 2 then Integer.from_bn_bytes(v)
             when 0
               len = v.byteslice(0, 4).unpack1("N")
               body = v.byteslice(4, len)
               n = Integer.from_bn_bytes(body)
               !body.empty? && body.getbyte(0) & 0x80 != 0 ? -(n - (1 << (body.bytesize * 8 - 1))) : n
             else raise ArgumentError, "invalid radix #{base}"
             end
           else raise TypeError, "Cannot convert #{v.class} into OpenSSL::BN"
           end
    rescue ArgumentError => e
      raise BNError, e.message if v.is_a?(String)
      raise
    end

    def to_i = @v
    alias to_int to_i
    def to_bn = self
    def coerce(o)
      case o
      when ::Integer then [BN.new(o), self]
      when String then [o, to_s]
      else raise TypeError, "Don't know how to coerce"
      end
    end

    def to_s(base = 10)
      case base
      when 10 then @v.to_s
      when 16
        return "0" if @v == 0
        h = @v.abs.to_s(16).upcase
        h = "0#{h}" if h.size.odd?
        @v < 0 ? "-#{h}" : h
      when 2 then @v.abs.to_bn_bytes
      when 0
        b = @v.abs.to_bn_bytes
        b = "\0".b + b if !b.empty? && b.getbyte(0) & 0x80 != 0
        b.setbyte(0, b.getbyte(0) | 0x80) if @v < 0
        [b.bytesize].pack("N") + b
      else raise ArgumentError, "invalid radix #{base}"
      end
    end

    def inspect = "#<OpenSSL::BN #{@v}>"
    def pretty_print(q) = q.text(inspect)
    def num_bits = @v.abs.bit_length
    def num_bytes = (num_bits + 7) / 8
    def zero? = @v == 0
    def one? = @v == 1
    def odd? = @v.odd?
    def negative? = @v < 0
    def bit_set?(n) = @v[n] == 1
    def set_bit!(n) = (@v |= 1 << n; self)
    def clear_bit!(n) = (@v &= ~(1 << n); self)
    def mask_bits!(n) = (@v &= (1 << n) - 1; self)
    def hash = @v.hash
    def eql?(o) = o.is_a?(BN) && o.to_i == @v
    def ==(o) = (o.is_a?(BN) || o.is_a?(::Integer)) && o.to_i == @v
    alias === ==
    def <=>(o) = @v <=> o.to_i
    alias cmp <=>
    def ucmp(o) = @v.abs <=> o.to_i.abs
    def copy(o) = (@v = o.to_i; self)
    def initialize_copy(o) = (@v = o.to_i; self)
    def +(o) = BN.new(@v + o.to_i)
    def -(o) = BN.new(@v - o.to_i)
    def *(o) = BN.new(@v * o.to_i)
    def /(o)
      d = o.to_i
      raise BNError, "div by zero" if d == 0
      q = @v.abs / d.abs
      q = -q if (@v < 0) ^ (d < 0)
      [BN.new(q), BN.new(@v - q * d)]
    end
    def %(o) = BN.new(@v.remainder(o.to_i))
    def **(o) = BN.new(@v**o.to_i)
    def -@ = BN.new(-@v)
    def +@ = self
    def abs = BN.new(@v.abs)
    def <<(n) = BN.new(@v << n)
    def >>(n) = BN.new(@v >> n)
    def lshift!(n) = (@v <<= n; self)
    def rshift!(n) = (@v >>= n; self)
    def sqr = BN.new(@v * @v)
    def gcd(o) = BN.new(@v.gcd(o.to_i))
    def mod_add(o, m) = BN.new((@v + o.to_i) % m.to_i)
    def mod_sub(o, m) = BN.new((@v - o.to_i) % m.to_i)
    def mod_mul(o, m) = BN.new((@v * o.to_i) % m.to_i)
    def mod_sqr(m) = BN.new((@v * @v) % m.to_i)
    def mod_exp(e, m) = BN.new(@v.pow(e.to_i, m.to_i))
    def mod_inverse(m)
      r = OpenSSL::BN.mod_inverse_int(@v, m.to_i)
      raise BNError, "no inverse" unless r
      BN.new(r)
    end

    def prime?(checks = nil) = JDPK.prime?(@v, 32)
    def prime_fasttest?(*) = prime?

    def self.mod_inverse_int(a, m)
      a %= m
      t, nt, r, nr = 0, 1, m, a
      while nr != 0
        q = r / nr
        t, nt = nt, t - q * nt
        r, nr = nr, r - q * nr
      end
      return nil if r != 1
      t % m
    end

    def get_flags(*) = 0
    def set_flags(*) = nil
  end
end

class Integer
  def to_bn = OpenSSL::BN.new(self)

  def self.from_bn_bytes(s)
    s.empty? ? 0 : s.unpack1("H*").to_i(16)
  end

  def to_bn_bytes(len = nil)
    h = to_s(16)
    h = "0#{h}" if h.size.odd?
    b = self == 0 ? "".b : [h].pack("H*")
    len && b.bytesize < len ? ("\0".b * (len - b.bytesize)) + b : b
  end
end

module OpenSSL
  module ASN1
    class ASN1Error < OpenSSLError; end

    UNIVERSAL_TAG_NAME = %w[EOC BOOLEAN INTEGER BIT_STRING OCTET_STRING NULL OBJECT OBJECT_DESCRIPTOR
                            EXTERNAL REAL ENUMERATED EMBEDDED_PDV UTF8STRING RELATIVE_OID nil nil SEQUENCE SET
                            NUMERICSTRING PRINTABLESTRING T61STRING VIDEOTEXSTRING IA5STRING UTCTIME
                            GENERALIZEDTIME GRAPHICSTRING ISO64STRING GENERALSTRING UNIVERSALSTRING
                            CHARACTER_STRING BMPSTRING].map { |n| n == "nil" ? nil : n }.freeze
    UNIVERSAL_TAG_NAME.each_with_index { |n, i| const_set(n, i) if n }

    CLASS_BITS = { UNIVERSAL: 0x00, APPLICATION: 0x40, CONTEXT_SPECIFIC: 0x80, PRIVATE: 0xc0 }.freeze

    # [short name, long name] by dotted oid
    OIDS = {
      "2.5.4.3" => %w[CN commonName], "2.5.4.4" => %w[SN surname], "2.5.4.5" => %w[serialNumber serialNumber],
      "2.5.4.6" => %w[C countryName], "2.5.4.7" => %w[L localityName], "2.5.4.8" => %w[ST stateOrProvinceName],
      "2.5.4.9" => %w[street streetAddress], "2.5.4.10" => %w[O organizationName],
      "2.5.4.11" => %w[OU organizationalUnitName], "2.5.4.12" => %w[title title], "2.5.4.42" => %w[GN givenName],
      "2.5.4.46" => %w[dnQualifier dnQualifier], "2.5.4.65" => %w[pseudonym pseudonym],
      "0.9.2342.19200300.100.1.25" => %w[DC domainComponent], "0.9.2342.19200300.100.1.1" => %w[UID userId],
      "1.2.840.113549.1.9.1" => %w[emailAddress emailAddress],
      "1.2.840.113549.1.9.7" => %w[challengePassword challengePassword],
      "1.2.840.113549.1.9.14" => %w[extReq Extension\ Request],
      "1.2.840.113549.1.1.1" => %w[rsaEncryption rsaEncryption],
      "1.2.840.113549.1.1.4" => %w[RSA-MD5 md5WithRSAEncryption],
      "1.2.840.113549.1.1.5" => %w[RSA-SHA1 sha1WithRSAEncryption],
      "1.2.840.113549.1.1.7" => %w[RSAES-OAEP rsaesOaep],
      "1.2.840.113549.1.1.8" => %w[MGF1 mgf1],
      "1.2.840.113549.1.1.10" => %w[RSASSA-PSS rsassaPss],
      "1.2.840.113549.1.1.11" => %w[RSA-SHA256 sha256WithRSAEncryption],
      "1.2.840.113549.1.1.12" => %w[RSA-SHA384 sha384WithRSAEncryption],
      "1.2.840.113549.1.1.13" => %w[RSA-SHA512 sha512WithRSAEncryption],
      "1.2.840.113549.1.1.14" => %w[RSA-SHA224 sha224WithRSAEncryption],
      "1.2.840.10040.4.1" => %w[DSA dsaEncryption],
      "1.2.840.10045.2.1" => %w[id-ecPublicKey id-ecPublicKey],
      "1.2.840.10045.3.1.7" => %w[prime256v1 prime256v1],
      "1.3.132.0.34" => %w[secp384r1 secp384r1], "1.3.132.0.35" => %w[secp521r1 secp521r1],
      "1.3.132.0.10" => %w[secp256k1 secp256k1],
      "1.2.840.10045.4.1" => %w[ecdsa-with-SHA1 ecdsa-with-SHA1],
      "1.2.840.10045.4.3.2" => %w[ecdsa-with-SHA256 ecdsa-with-SHA256],
      "1.2.840.10045.4.3.3" => %w[ecdsa-with-SHA384 ecdsa-with-SHA384],
      "1.2.840.10045.4.3.4" => %w[ecdsa-with-SHA512 ecdsa-with-SHA512],
      "1.3.101.112" => %w[ED25519 ED25519], "1.3.101.110" => %w[X25519 X25519],
      "1.3.14.3.2.26" => %w[SHA1 sha1], "1.2.840.113549.2.5" => %w[MD5 md5],
      "2.16.840.1.101.3.4.2.1" => %w[SHA256 sha256], "2.16.840.1.101.3.4.2.2" => %w[SHA384 sha384],
      "2.16.840.1.101.3.4.2.3" => %w[SHA512 sha512], "2.16.840.1.101.3.4.2.4" => %w[SHA224 sha224],
      "1.2.840.113549.2.7" => %w[hmacWithSHA1 hmacWithSHA1], "1.2.840.113549.2.9" => %w[hmacWithSHA256 hmacWithSHA256],
      "1.2.840.113549.2.10" => %w[hmacWithSHA384 hmacWithSHA384], "1.2.840.113549.2.11" => %w[hmacWithSHA512 hmacWithSHA512],
      "1.2.840.113549.1.5.12" => %w[PBKDF2 PBKDF2], "1.2.840.113549.1.5.13" => %w[PBES2 PBES2],
      "2.16.840.1.101.3.4.1.2" => %w[AES-128-CBC aes-128-cbc], "2.16.840.1.101.3.4.1.22" => %w[AES-192-CBC aes-192-cbc],
      "2.16.840.1.101.3.4.1.42" => %w[AES-256-CBC aes-256-cbc],
      "2.5.29.14" => %w[subjectKeyIdentifier X509v3\ Subject\ Key\ Identifier],
      "2.5.29.15" => %w[keyUsage X509v3\ Key\ Usage],
      "2.5.29.17" => %w[subjectAltName X509v3\ Subject\ Alternative\ Name],
      "2.5.29.18" => %w[issuerAltName X509v3\ Issuer\ Alternative\ Name],
      "2.5.29.19" => %w[basicConstraints X509v3\ Basic\ Constraints],
      "2.5.29.31" => %w[crlDistributionPoints X509v3\ CRL\ Distribution\ Points],
      "2.5.29.32" => %w[certificatePolicies X509v3\ Certificate\ Policies],
      "2.5.29.35" => %w[authorityKeyIdentifier X509v3\ Authority\ Key\ Identifier],
      "2.5.29.37" => %w[extendedKeyUsage X509v3\ Extended\ Key\ Usage],
      "1.3.6.1.5.5.7.1.1" => %w[authorityInfoAccess Authority\ Information\ Access],
      "1.3.6.1.5.5.7.3.1" => %w[serverAuth TLS\ Web\ Server\ Authentication],
      "1.3.6.1.5.5.7.3.2" => %w[clientAuth TLS\ Web\ Client\ Authentication],
      "1.3.6.1.5.5.7.3.3" => %w[codeSigning Code\ Signing],
      "1.3.6.1.5.5.7.3.4" => %w[emailProtection E-mail\ Protection],
      "1.3.6.1.5.5.7.3.8" => %w[timeStamping Time\ Stamping],
      "1.3.6.1.5.5.7.3.9" => %w[OCSPSigning OCSP\ Signing],
      "1.3.6.1.5.5.7.48.1" => %w[OCSP OCSP], "1.3.6.1.5.5.7.48.2" => %w[caIssuers CA\ Issuers],
      "2.16.840.1.113730.1.13" => %w[nsComment Netscape\ Comment],
      "2.16.840.1.113730.1.1" => %w[nsCertType Netscape\ Cert\ Type],
    }.freeze
    NAMES = {}
    OIDS.each { |o, (s, l)| NAMES[s] ||= o; NAMES[l] ||= o }
    NAMES.freeze

    def self.oid_of(name)
      return name if name.match?(/\A\d+(\.\d+)+\z/)
      NAMES[name] || raise(ASN1Error, "invalid OBJECT ID #{name}")
    end

    class ASN1Data
      attr_accessor :value, :tag, :tag_class, :indefinite_length
      alias infinite_length indefinite_length
      alias infinite_length= indefinite_length=

      def initialize(value, tag, tag_class)
        raise ASN1Error, "invalid tag class" unless tag_class.is_a?(Symbol)
        @value = value
        @tag = tag
        @tag_class = tag_class
        @indefinite_length = false
      end

      def to_der
        if @value.is_a?(Array)
          body = @value.map(&:to_der).join.b
          ASN1.header(@tag, @tag_class, true, body.bytesize, @indefinite_length) + body + (@indefinite_length ? "\0\0".b : "".b)
        else
          v = @value.to_s.b
          ASN1.header(@tag, @tag_class, false, v.bytesize) + v
        end
      end
    end

    class Primitive < ASN1Data
      attr_accessor :tagging

      def initialize(value, tag = nil, tagging = nil, tag_class = nil)
        tag_class ||= tag ? :CONTEXT_SPECIFIC : :UNIVERSAL
        tag ||= self.class::TAG
        if tag_class == :UNIVERSAL && tag > 30 then raise ASN1Error, "tag number for :UNIVERSAL too large" end
        super(value, tag, tag_class)
        @tagging = tagging
      end

      def to_der
        body = der_value
        explicit = @tagging == :EXPLICIT
        if explicit
          inner = ASN1.header(self.class::TAG, :UNIVERSAL, false, body.bytesize) + body
          ASN1.header(@tag, @tag_class, true, inner.bytesize) + inner
        else
          ASN1.header(@tag, @tag_class, false, body.bytesize) + body
        end
      end

      def der_value = @value.to_s.b
    end

    class Constructive < ASN1Data
      include Enumerable
      attr_accessor :tagging

      def initialize(value, tag = nil, tagging = nil, tag_class = nil)
        tag_class ||= tag ? :CONTEXT_SPECIFIC : :UNIVERSAL
        tag ||= self.class.const_defined?(:TAG) ? self.class::TAG : nil
        raise ASN1Error, "tag must be given" unless tag
        super(value, tag, tag_class)
        @tagging = tagging
      end

      def each(&) = (@value.each(&); self)

      def to_der
        items = @value.dup
        if @indefinite_length && !(items.last.is_a?(EndOfContent))
          # CRuby appends EOC itself
        end
        body = items.map(&:to_der).join.b
        body << "\0\0".b if @indefinite_length && !items.last.is_a?(EndOfContent)
        utag = self.class.const_defined?(:TAG) ? self.class::TAG : @tag
        if @tagging == :EXPLICIT
          inner = ASN1.header(utag, :UNIVERSAL, true, body.bytesize, @indefinite_length) + body
          ASN1.header(@tag, @tag_class, true, inner.bytesize, @indefinite_length) + inner
        else
          ASN1.header(@tag, @tag_class, true, body.bytesize, @indefinite_length) + body
        end
      end
    end

    { "EndOfContent" => 0, "Boolean" => 1, "Integer" => 2, "Enumerated" => 10, "BitString" => 3,
      "OctetString" => 4, "UTF8String" => 12, "NumericString" => 18, "PrintableString" => 19,
      "T61String" => 20, "VideotexString" => 21, "IA5String" => 22, "GraphicString" => 25,
      "ISO64String" => 26, "GeneralString" => 27, "UniversalString" => 28, "BMPString" => 30,
      "Null" => 5, "ObjectId" => 6, "UTCTime" => 23, "GeneralizedTime" => 24 }.each do |n, t|
      c = const_set(n, Class.new(Primitive))
      c.const_set(:TAG, t)
    end
    const_set(:Sequence, Class.new(Constructive)).const_set(:TAG, 16)
    const_set(:Set, Class.new(Constructive)).const_set(:TAG, 17)

    class EndOfContent
      def initialize = super("".b, 0, nil, :UNIVERSAL)
      def to_der = "\0\0".b
    end

    class Boolean
      def der_value = (@value ? "\xff".b : "\0".b)
    end

    class Integer
      def der_value = ASN1.int_bytes(@value.to_i)
    end

    class Enumerated
      def der_value = ASN1.int_bytes(@value.to_i)
    end

    class Null
      def initialize(value = nil, *rest)
        raise ASN1Error, "nil expected" unless value.nil?
        super
      end
      def der_value = "".b
    end

    class BitString
      attr_accessor :unused_bits
      def initialize(*)
        super
        @unused_bits = 0
      end
      def der_value = @unused_bits.chr.b + @value.to_s.b
    end

    class ObjectId
      def self.register(oid, sn, ln) = true

      def oid = ASN1.oid_of(@value.to_s)
      def sn = OIDS[oid]&.first || oid
      def ln = OIDS[oid]&.last || oid
      alias short_name sn
      alias long_name ln
      def ==(o) = o.is_a?(ObjectId) && oid == o.oid
      def der_value
        ids = oid.split(".").map(&:to_i)
        raise ASN1Error, "invalid OBJECT ID" if ids.size < 2
        out = [ids[0] * 40 + ids[1]] + ids[2..]
        out.map { |n| ASN1.base128(n) }.join.b
      end
    end

    class UTCTime
      def der_value = @value.getutc.strftime("%y%m%d%H%M%SZ").b
    end

    class GeneralizedTime
      def der_value = @value.getutc.strftime("%Y%m%d%H%M%SZ").b
    end

    class UTF8String
      def der_value = @value.to_s.dup.force_encoding("BINARY")
    end

    module_function

    def header(tag, tag_class, constructed, len, indefinite = false)
      cls = CLASS_BITS.fetch(tag_class) { raise ASN1Error, "invalid tag class" }
      first = cls | (constructed ? 0x20 : 0)
      h = if tag < 31
            (first | tag).chr.b
          else
            (first | 31).chr.b + base128(tag)
          end
      h + (indefinite ? "\x80".b : length_bytes(len))
    end

    def length_bytes(len)
      return len.chr.b if len < 128
      b = len.to_bn_bytes
      (0x80 | b.bytesize).chr.b + b
    end

    def base128(n)
      out = [n & 0x7f]
      n >>= 7
      while n > 0
        out.unshift(0x80 | (n & 0x7f))
        n >>= 7
      end
      out.pack("C*")
    end

    def int_bytes(n)
      if n >= 0
        b = n.to_bn_bytes
        b = "\0".b if b.empty?
        b.getbyte(0) & 0x80 != 0 ? "\0".b + b : b
      else
        len = ((-n - 1).bit_length / 8) + 1
        (n + (1 << (len * 8))).to_bn_bytes(len)
      end
    end

    def decode_int(b)
      return 0 if b.empty?
      n = ::Integer.from_bn_bytes(b)
      b.getbyte(0) & 0x80 != 0 ? n - (1 << (b.bytesize * 8)) : n
    end

    # -> [node, offset after it]
    MAX_DEPTH = 128

    def parse(der, pos, limit = der.bytesize, depth = 0)
      raise ASN1Error, "nested too deep" if depth > MAX_DEPTH
      start = pos
      raise ASN1Error, "too long" if pos >= limit
      b = der.getbyte(pos)
      pos += 1
      cls = CLASS_BITS.key(b & 0xc0)
      constructed = b & 0x20 != 0
      tag = b & 0x1f
      if tag == 31
        tag = 0
        loop do
          raise ASN1Error, "too long" if pos >= limit
          c = der.getbyte(pos)
          pos += 1
          tag = (tag << 7) | (c & 0x7f)
          raise ASN1Error, "tag number too large" if tag > 0xffffff
          break if c & 0x80 == 0
        end
      end
      raise ASN1Error, "header too long" if pos >= limit
      l = der.getbyte(pos)
      pos += 1
      indefinite = false
      if l == 0x80
        indefinite = true
        len = nil
      elsif l > 0x80
        n = l & 0x7f
        raise ASN1Error, "header too long" if pos + n > limit
        len = ::Integer.from_bn_bytes(der.byteslice(pos, n))
        pos += n
      else
        len = l
      end
      raise ASN1Error, "too long" if len && pos + len > limit
      if constructed
        items = []
        if indefinite
          loop do
            node, pos = parse(der, pos, limit, depth + 1)
            items << node
            break if node.is_a?(EndOfContent)
          end
        else
          stop = pos + len
          while pos < stop
            node, pos = parse(der, pos, stop, depth + 1)
            items << node
          end
        end
        node = if cls == :UNIVERSAL && tag == 16
                 Sequence.new(items)
               elsif cls == :UNIVERSAL && tag == 17
                 Set.new(items)
               elsif cls == :UNIVERSAL
                 Constructive.new(items, tag, nil, :UNIVERSAL)
               else
                 ASN1Data.new(items, tag, cls)
               end
        node.indefinite_length = indefinite
        [node, pos]
      else
        raise ASN1Error, "indefinite length for primitive value" if indefinite
        v = der.byteslice(pos, len)
        pos += len
        return [ASN1Data.new(v, tag, cls), pos] unless cls == :UNIVERSAL
        node = case tag
               when 0 then EndOfContent.new
               when 1 then Boolean.new(v != "\0".b)
               when 2 then Integer.new(BN.new(decode_int(v)))
               when 10 then Enumerated.new(BN.new(decode_int(v)))
               when 3
                 bs = BitString.new(v.byteslice(1..) || "".b)
                 bs.unused_bits = v.getbyte(0).to_i
                 bs
               when 5 then Null.new(nil)
               when 6 then ObjectId.new(decode_oid(v))
               when 23 then UTCTime.new(parse_time(v.to_s, true))
               when 24 then GeneralizedTime.new(parse_time(v.to_s, false))
               when 12 then UTF8String.new(v)
               else
                 k = { 4 => OctetString, 18 => NumericString, 19 => PrintableString, 20 => T61String,
                       21 => VideotexString, 22 => IA5String, 25 => GraphicString, 26 => ISO64String,
                       27 => GeneralString, 28 => UniversalString, 30 => BMPString }[tag]
                 k ? k.new(v) : Primitive.allocate.tap { |p| p.send(:_init, v, tag) }
               end
        [node, pos]
      end
    end

    def decode_oid(v)
      ids = []
      n = 0
      v.each_byte do |c|
        n = (n << 7) | (c & 0x7f)
        if c & 0x80 == 0
          ids << n
          n = 0
        end
      end
      first = ids.shift.to_i
      a, b = first < 80 ? first.divmod(40) : [2, first - 80]
      oid = ([a, b] + ids).join(".")
      OIDS[oid] ? OIDS[oid][0] : oid
    end

    def parse_time(s, utc)
      raise ASN1Error, "invalid time" unless s =~ (utc ? /\A(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)?Z\z/ : /\A(\d{4})(\d\d)(\d\d)(\d\d)(\d\d)(\d\d)?(?:\.\d+)?Z\z/)
      y = $1.to_i
      y += y < 50 ? 2000 : 1900 if utc
      Time.utc(y, $2.to_i, $3.to_i, $4.to_i, $5.to_i, $6.to_i)
    rescue ArgumentError
      raise ASN1Error, "invalid time"
    end

    def decode(der)
      der = der.to_der if der.respond_to?(:to_der)
      der = der.to_s.b
      node, pos = parse(der, 0)
      raise ASN1Error, "extra data" if pos != der.bytesize
      node
    end

    def decode_all(der)
      der = der.to_s.b
      out = []
      pos = 0
      while pos < der.bytesize
        node, pos = parse(der, pos)
        out << node
      end
      out
    end

    def traverse(der, &blk)
      walk = lambda do |node, depth|
        blk.call(depth, 0, 0, 0, node.value.is_a?(Array), node.tag_class, node.tag)
        node.value.each { |c| walk.(c, depth + 1) } if node.value.is_a?(Array)
      end
      walk.(decode(der), 0)
      nil
    end

    %w[Boolean Integer Enumerated BitString OctetString UTF8String NumericString PrintableString
       T61String VideotexString IA5String GraphicString ISO64String GeneralString UniversalString
       BMPString Null ObjectId UTCTime GeneralizedTime Sequence Set EndOfContent].each do |n|
      define_method(n) { |*a| ASN1.const_get(n).new(*a) }
      module_function n
    end
  end
end

class OpenSSL::ASN1::Primitive
  private def _init(v, tag)
    @value = v
    @tag = tag
    @tag_class = :UNIVERSAL
    @indefinite_length = false
  end
end
