# frozen_string_literal: true
# jdruby: OpenSSL::X509 (Name, Extension, ExtensionFactory, Certificate, Store,
# StoreContext) in Ruby over lib/openssl/asn1.rb and lib/openssl/pkey.rb.
module OpenSSL
  module X509
    class NameError < OpenSSLError; end
    class ExtensionError < OpenSSLError; end
    class CertificateError < OpenSSLError; end
    class StoreError < OpenSSLError; end
    class RequestError < OpenSSLError; end
    class CRLError < OpenSSLError; end
    class AttributeError < OpenSSLError; end
    class RevokedError < OpenSSLError; end

    DEFAULT_CERT_FILE = "/etc/ssl/certs/ca-certificates.crt"
    DEFAULT_CERT_DIR = "/etc/ssl/certs"
    DEFAULT_CERT_FILE_ENV = "SSL_CERT_FILE"
    DEFAULT_CERT_DIR_ENV = "SSL_CERT_DIR"
    DEFAULT_PRIVATE_DIR = "/usr/lib/ssl/private"

    V_OK = 0
    V_ERR_UNABLE_TO_GET_ISSUER_CERT = 2
    V_ERR_CERT_SIGNATURE_FAILURE = 7
    V_ERR_CERT_NOT_YET_VALID = 9
    V_ERR_CERT_HAS_EXPIRED = 10
    V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT = 18
    V_ERR_SELF_SIGNED_CERT_IN_CHAIN = 19
    V_ERR_UNABLE_TO_GET_ISSUER_CERT_LOCALLY = 20
    V_ERR_UNABLE_TO_VERIFY_LEAF_SIGNATURE = 21
    V_ERR_CERT_REJECTED = 28
    V_ERR_HOSTNAME_MISMATCH = 62
    V_ERR_INVALID_CA = 79
    V_ERR_PATH_LENGTH_EXCEEDED = 25
    V_ERR_INVALID_PURPOSE = 26
    V_FLAG_CRL_CHECK = 0x4
    V_FLAG_CRL_CHECK_ALL = 0x8
    V_FLAG_PARTIAL_CHAIN = 0x80000
    PURPOSE_SSL_CLIENT = 1
    PURPOSE_SSL_SERVER = 2
    PURPOSE_ANY = 7
    TRUST_COMPAT = 1
    TRUST_SSL_CLIENT = 2
    TRUST_SSL_SERVER = 3

    ERROR_STRINGS = {
      0 => "ok", 2 => "unable to get issuer certificate", 7 => "certificate signature failure",
      9 => "certificate is not yet valid", 10 => "certificate has expired",
      18 => "self-signed certificate", 19 => "self-signed certificate in certificate chain",
      20 => "unable to get local issuer certificate", 21 => "unable to verify the first certificate",
      28 => "certificate rejected", 79 => "invalid CA certificate", 25 => "path length constraint exceeded",
      26 => "unsupported certificate purpose",
    }.freeze

    module Util
      module_function

      def to_der(x)
        x = x.read if x.respond_to?(:read)
        x = x.to_s
        if x.include?("-----BEGIN ")
          d = PEM.decode_all(x).first
          raise ASN1::ASN1Error, "PEM_read_bio: no start line" unless d
          d[1]
        else
          x.b
        end
      end

      # raw bytes of the n-th element of a DER SEQUENCE
      def element_raw(der, n)
        pos = 1
        l = der.getbyte(pos)
        pos += l < 0x80 ? 1 : 1 + (l & 0x7f)
        n.times { _, pos = ASN1.parse(der, pos) }
        _, stop = ASN1.parse(der, pos)
        der.byteslice(pos, stop - pos)
      end

      def time_node(t)
        t = t.getutc
        t.year.between?(1950, 2049) ? ASN1::UTCTime.new(t) : ASN1::GeneralizedTime.new(t)
      end

      def sig_alg(key, digest)
        h = PKey::Util.digest_name(digest)
        case key.oid
        when "rsaEncryption"
          name = { "SHA1" => "sha1WithRSAEncryption", "SHA256" => "sha256WithRSAEncryption", "SHA384" => "sha384WithRSAEncryption",
                   "SHA512" => "sha512WithRSAEncryption", "SHA224" => "sha224WithRSAEncryption", "MD5" => "md5WithRSAEncryption" }[h || "SHA256"]
          ASN1::Sequence.new([ASN1::ObjectId.new(name), ASN1::Null.new(nil)])
        when "id-ecPublicKey"
          ASN1::Sequence.new([ASN1::ObjectId.new("ecdsa-with-#{h || 'SHA256'}")])
        when "ED25519"
          ASN1::Sequence.new([ASN1::ObjectId.new("ED25519")])
        else raise CertificateError, "unsupported key type"
        end
      end

      # verify signature `sig` (bytes) over `tbs` with algorithm node `alg`
      def verify_sig(key, alg, tbs, sig)
        name = alg.value[0].ln
        case name
        when /\A(sha\d+|md5)WithRSAEncryption\z/
          key.is_a?(PKey::RSA) && key.verify($1.upcase, sig, tbs)
        when /\Aecdsa-with-(SHA\d+)\z/
          key.is_a?(PKey::EC) && key.verify($1, sig, tbs)
        when "ED25519"
          key.respond_to?(:raw_public_key) && key.oid == "ED25519" && key.verify(nil, sig, tbs)
        when "rsassaPss"
          return false unless key.is_a?(PKey::RSA)
          p = alg.value[1]&.value || []
          h = p.find { |x| x.tag == 0 }&.value&.first&.value&.first&.sn || "SHA1"
          sl = p.find { |x| x.tag == 2 }&.value&.first&.value&.to_i || 20
          key.verify_pss(h, sig, tbs, salt_length: sl, mgf1_hash: h)
        else
          false
        end
      rescue PKey::PKeyError
        false
      end
    end

    class Name
      include Comparable
      COMPAT = 0
      RFC2253 = 17892119
      ONELINE = 8520479
      MULTILINE = 44302342

      DEFAULT_OBJECT_TYPE = ASN1::UTF8STRING
      OBJECT_TYPE_TEMPLATE = Hash.new(DEFAULT_OBJECT_TYPE).merge(
        "C" => ASN1::PRINTABLESTRING, "countryName" => ASN1::PRINTABLESTRING,
        "serialNumber" => ASN1::PRINTABLESTRING, "dnQualifier" => ASN1::PRINTABLESTRING,
        "DC" => ASN1::IA5STRING, "domainComponent" => ASN1::IA5STRING,
        "emailAddress" => ASN1::IA5STRING
      ).freeze

      STRING_CLASSES = { 12 => ASN1::UTF8String, 19 => ASN1::PrintableString, 22 => ASN1::IA5String,
                         20 => ASN1::T61String, 30 => ASN1::BMPString, 28 => ASN1::UniversalString,
                         18 => ASN1::NumericString }.freeze

      def self.parse_openssl(str, template = OBJECT_TYPE_TEMPLATE)
        ary = if str.start_with?("/")
                str.split(%r{(?<!\\)/}).drop(1)
              else
                str.split(/,\s*/)
              end
        pairs = ary.map { |e| e.split("=", 2).map { |x| x.gsub(%r{\\(.)}, '\1') } }
        # CRuby: add_entry(oid, nil) -> StringValue(nil)
        raise TypeError, "no implicit conversion of nil into String" if pairs.any? { |pr| pr.size < 2 }
        new(pairs, template)
      end

      def self.parse_rfc2253(str, template = OBJECT_TYPE_TEMPLATE)
        parts = str.scan(/(?:\\.|[^,\\])+/).map { |e| e.split("=", 2).map { |x| x.strip.gsub(/\\(.)/, '\1') } }
        new(parts.reverse, template)
      end

      class << self
        alias parse parse_openssl
      end

      def initialize(arg = nil, template = OBJECT_TYPE_TEMPLATE)
        @entries = [] # [oid, value(String), tag, set_index]
        case arg
        when nil then nil
        when Array then arg.each { |oid, v, t| add_entry(oid, v, t || template[oid]) }
        when String
          seq = ASN1.decode(arg.b)
          seq.value.each_with_index do |set, i|
            set.value.each do |atv|
              @entries << [atv.value[0].oid, atv.value[1].value, atv.value[1].tag, i]
            end
          end
        else raise TypeError, "wrong argument type #{arg.class}"
        end
      end

      def initialize_copy(o) = (@entries = o.instance_variable_get(:@entries).map(&:dup); self)

      def add_entry(oid, value, type = nil, loc: -1, set: 0)
        o = begin
          ASN1.oid_of(oid.to_s)
        rescue ASN1::ASN1Error
          raise NameError, "X509_NAME_add_entry_by_txt: name=#{oid}"
        end
        type ||= OBJECT_TYPE_TEMPLATE[oid.to_s]
        idx = @entries.empty? ? 0 : @entries.last[3] + 1
        idx = @entries.last[3] if set == -1 && !@entries.empty?
        e = [o, value.to_s, type, idx]
        loc == -1 ? @entries << e : @entries.insert(loc, e)
        self
      end

      def to_a = @entries.map { |o, v, t| [ASN1::OIDS[o]&.first || o, v, t] }
      def entries = to_a

      def to_der
        sets = @entries.group_by { |e| e[3] }.values.map do |es|
          ASN1::Set.new(es.map do |o, v, t|
            k = STRING_CLASSES[t] || ASN1::UTF8String
            ASN1::Sequence.new([ASN1::ObjectId.new(o), k.new(v)])
          end)
        end
        ASN1::Sequence.new(sets).to_der
      end

      def short(o) = ASN1::OIDS[o]&.first || o
      private :short

      def esc2253(v)
        v = v.gsub(/([,+"\\<>;])/, '\\\\\1')
        v = "\\#{v}" if v.start_with?("#", " ")
        v = v.sub(/ \z/, "\\ ")
        v
      end
      private :esc2253

      def to_s(format = nil)
        case format
        when nil, COMPAT
          @entries.map { |o, v| "/#{short(o)}=#{v}" }.join
        when RFC2253
          @entries.reverse.map { |o, v| "#{short(o)}=#{esc2253(v)}" }.join(",")
        when ONELINE
          @entries.map { |o, v| "#{short(o)} = #{v}" }.join(", ")
        when MULTILINE
          w = @entries.map { |o, _| (ASN1::OIDS[o]&.last || o).size }.max.to_i
          @entries.map { |o, v| "#{(ASN1::OIDS[o]&.last || o).rjust(w)} = #{v}" }.join("\n")
        else
          @entries.reverse.map { |o, v| "#{short(o)}=#{esc2253(v)}" }.join(",")
        end
      end

      def to_utf8 = to_s(RFC2253).dup.force_encoding("UTF-8")
      def inspect = "#<#{self.class} #{self}>"
      def pretty_print(q) = q.text(inspect)

      def cmp(o)
        return nil unless o.is_a?(Name)
        c = canon <=> o.canon
        c.zero? ? 0 : (c < 0 ? -1 : 1)
      end
      alias <=> cmp
      def eql?(o) = o.is_a?(Name) && cmp(o) == 0
      def ==(o) = eql?(o)
      def hash = canon.hash
      def hash_old = canon.hash & 0xffffffff
      def canon = @entries.map { |o, v, _, i| [i, o, v.downcase.strip.squeeze(" ")] }.inspect
      protected :canon
    end

    class Extension
      attr_reader :oid
      attr_writer :critical

      KU_BITS = ["Digital Signature", "Non Repudiation", "Key Encipherment", "Data Encipherment", "Key Agreement",
                 "Certificate Sign", "CRL Sign", "Encipher Only", "Decipher Only"].freeze

      def initialize(*a)
        if a.size == 1
          n = a[0].is_a?(String) ? ASN1.decode(Util.to_der(a[0])) : a[0]
          v = n.value
          @oid = v[0].sn
          @critical = v.size == 3 ? v[1].value : false
          @der = v[-1].value
        else
          oid, value, crit = a
          @oid = ASN1::ObjectId.new(oid).sn
          @der = value.is_a?(ASN1::ASN1Data) ? value.to_der : value.to_s.b
          @critical = crit ? true : false
        end
      end

      def oid=(o)
        (@oid = ASN1::ObjectId.new(o).sn)
      end
      def value=(v)
        (@der = v.is_a?(ASN1::ASN1Data) ? v.to_der : v.to_s.b)
      end
      def critical? = @critical
      def value_der = @der

      def to_der
        a = [ASN1::ObjectId.new(@oid)]
        a << ASN1::Boolean.new(true) if @critical
        a << ASN1::OctetString.new(@der)
        ASN1::Sequence.new(a).to_der
      end

      def to_a = [@oid, value, @critical]
      def to_h = { "oid" => @oid, "value" => value, "critical" => @critical }
      def to_s = "#{@oid} = #{@critical ? 'critical, ' : ''}#{value}"
      def inspect = "#<#{self.class} oid=#{@oid.inspect} value=#{value.inspect} critical=#{@critical}>"
      def ==(o) = o.is_a?(Extension) && o.to_der == to_der

      def self.hexc(s) = s.unpack1("H*").upcase.scan(/../).join(":")

      def self.general_name(g)
        case g.tag
        when 1 then "email:#{g.value}"
        when 2 then "DNS:#{g.value}"
        when 6 then "URI:#{g.value}"
        when 7
          b = g.value.to_s.b
          ip = b.bytesize == 4 ? b.bytes.join(".") : b.unpack("n*").map { |x| x.to_s(16).upcase }.join(":")
          "IP Address:#{ip}"
        when 4 then "DirName:#{Name.new(g.value[0].to_der)}"
        else "othername:<unsupported>"
        end
      end

      def value
        n = ASN1.decode(@der)
        case @oid
        when "basicConstraints"
          ca = n.value.find { |x| x.is_a?(ASN1::Boolean) }&.value
          pl = n.value.find { |x| x.is_a?(ASN1::Integer) }&.value
          s = "CA:#{ca ? 'TRUE' : 'FALSE'}"
          pl ? "#{s}, pathlen:#{pl.to_i}" : s
        when "keyUsage"
          bits = n.value.to_s.b.unpack1("B*").to_s
          KU_BITS.each_with_index.select { |_, i| bits[i] == "1" }.map(&:first).join(", ")
        when "extendedKeyUsage"
          n.value.map(&:ln).join(", ")
        when "subjectKeyIdentifier"
          Extension.hexc(n.value)
        when "authorityKeyIdentifier"
          k = n.value.find { |x| x.tag == 0 }
          k ? "#{Extension.hexc(k.value)}" : ""
        when "subjectAltName", "issuerAltName"
          n.value.map { |g| Extension.general_name(g) }.join(", ")
        when "nsComment"
          n.value.to_s
        when "authorityInfoAccess"
          n.value.map { |ad| "#{ad.value[0].ln} - #{Extension.general_name(ad.value[1])}" }.join("\n")
        when "crlDistributionPoints"
          n.value.map { |dp| "Full Name:\n  #{dp.value[0].value[0].value.map { |g| Extension.general_name(g) }.join(', ')}" }.join("\n")
        else
          n.respond_to?(:value) && n.value.is_a?(String) ? n.value : Extension.hexc(@der)
        end
      rescue ASN1::ASN1Error, NoMethodError
        Extension.hexc(@der)
      end
    end

    class ExtensionFactory
      attr_accessor :issuer_certificate, :subject_certificate, :subject_request, :crl, :config

      def initialize(issuer_cert = nil, subject_cert = nil, request = nil, crl = nil)
        @issuer_certificate = issuer_cert
        @subject_certificate = subject_cert
        @subject_request = request
        @crl = crl
      end

      KU = %w[digitalSignature nonRepudiation keyEncipherment dataEncipherment keyAgreement keyCertSign cRLSign encipherOnly decipherOnly].freeze

      def create_ext(oid, value, critical = false)
        sn = begin
          ASN1::ObjectId.new(oid).sn
        rescue ASN1::ASN1Error
          raise ExtensionError, "unknown OID `#{oid}'"
        end
        value = value.to_s
        if value.start_with?("critical,")
          critical = true
          value = value.sub(/\Acritical,\s*/, "")
        end
        items = value.split(/,\s*/)
        node = case sn
               when "basicConstraints"
                 a = []
                 items.each do |i|
                   k, v = i.split(":", 2)
                   case k.strip
                   when "CA" then a << ASN1::Boolean.new(true) if v.strip.upcase == "TRUE"
                   when "pathlen" then a << ASN1::Integer.new(v.to_i)
                   end
                 end
                 ASN1::Sequence.new(a)
               when "keyUsage"
                 bits = Array.new(9, "0")
                 items.each { |i| bits[KU.index(i.strip) || raise(ExtensionError, "invalid key usage #{i}")] = "1" }
                 s = bits.join.sub(/0+\z/, "")
                 n = (s.size + 7) / 8 * 8
                 bs = ASN1::BitString.new([s.ljust(n, "0")].pack("B*"))
                 bs.unused_bits = s.empty? ? 0 : n - s.size
                 bs
               when "extendedKeyUsage"
                 ASN1::Sequence.new(items.map { |i| ASN1::ObjectId.new(i.strip) })
               when "subjectKeyIdentifier"
                 kid = if value == "hash"
                         raise ExtensionError, "no subject certificate" unless @subject_certificate || @subject_request
                         ExtensionFactory.key_id((@subject_certificate || @subject_request).public_key)
                       else
                         [value.delete(":")].pack("H*")
                       end
                 ASN1::OctetString.new(kid)
               when "authorityKeyIdentifier"
                 ic = @issuer_certificate || raise(ExtensionError, "no issuer certificate")
                 ski = ic.extensions.find { |e| e.oid == "subjectKeyIdentifier" }
                 kid = ski ? ASN1.decode(ski.value_der).value : ExtensionFactory.key_id(ic.public_key)
                 ASN1::Sequence.new([ASN1::ASN1Data.new(kid, 0, :CONTEXT_SPECIFIC)])
               when "subjectAltName", "issuerAltName"
                 ASN1::Sequence.new(items.map do |i|
                   k, v = i.split(":", 2)
                   case k.strip
                   when "DNS" then ASN1::ASN1Data.new(v, 2, :CONTEXT_SPECIFIC)
                   when "email" then ASN1::ASN1Data.new(v, 1, :CONTEXT_SPECIFIC)
                   when "URI" then ASN1::ASN1Data.new(v, 6, :CONTEXT_SPECIFIC)
                   when "IP"
                     require "ipaddr"
                     ASN1::ASN1Data.new(IPAddr.new(v).hton, 7, :CONTEXT_SPECIFIC)
                   else raise ExtensionError, "unsupported general name #{k}"
                   end
                 end)
               when "nsComment" then ASN1::IA5String.new(value)
               else raise ExtensionError, "unsupported extension #{sn} in jdruby"
               end
        Extension.new(sn, node.to_der, critical)
      end
      alias create_extension_by_txt create_ext

      def create_extension(*a)
        return Extension.new(a[0]) if a.size == 1 && !a[0].is_a?(Array)
        a = a[0] if a.size == 1
        create_ext(*a)
      end

      def create_ext_from_array(a) = create_ext(*a)
      def create_ext_from_string(s)
        oid, v = s.split(/\s*=\s*/, 2)
        create_ext(oid, v)
      end
      def create_ext_from_hash(h) = create_ext(h["oid"], h["value"], h["critical"])

      def self.key_id(pkey)
        spki = ASN1.decode(pkey.public_to_der)
        OpenSSL::Digest.digest("SHA1", spki.value[1].value)
      end
    end

    class Certificate
      include Comparable

      attr_accessor :version, :subject, :issuer, :not_before, :not_after
      attr_reader :signature_algorithm_node

      def self.load(data)
        s = data.to_s
        return [new(s)] unless s.include?("-----BEGIN ")
        PEM.decode_all(s).select { |l, _| l == "CERTIFICATE" || l == "TRUSTED CERTIFICATE" }.map { |_, d| new(d) }
      end

      def self.load_file(path) = load(File.binread(path))

      def initialize(arg = nil)
        @version = 0
        @serial = 0
        @extensions = []
        @subject = Name.new
        @issuer = Name.new
        return if arg.nil?
        der = begin
          Util.to_der(arg)
        rescue ASN1::ASN1Error => e
          raise CertificateError, e.message
        end
        parse(der)
      rescue ASN1::ASN1Error, NoMethodError, TypeError => e
        raise CertificateError, "PEM_read_bio_X509: #{e.message}"
      end

      def parse(der)
        @der = der
        top = ASN1.decode(der)
        tbs, alg, sig = top.value
        @tbs_raw = Util.element_raw(der, 0)
        @signature_algorithm_node = alg
        @signature = sig.value
        f = tbs.value.dup
        @version = 0
        if f[0].tag_class == :CONTEXT_SPECIFIC && f[0].tag == 0
          @version = f.shift.value[0].value.to_i
        end
        @serial = f.shift.value.to_i
        f.shift # signature alg inside tbs
        issuer = f.shift
        @issuer = Name.new(issuer.to_der)
        validity = f.shift
        @not_before, @not_after = validity.value.map(&:value)
        @subject = Name.new(f.shift.to_der)
        @spki = f.shift
        @extensions = []
        f.each do |x|
          next unless x.tag_class == :CONTEXT_SPECIFIC && x.tag == 3
          x.value[0].value.each { |e| @extensions << Extension.new(e) }
        end
      end
      private :parse

      def initialize_copy(o)
        super
        @extensions = o.extensions.dup
        @subject = o.subject.dup
        @issuer = o.issuer.dup
      end

      def serial = BN.new(@serial)
      def serial=(v)
        (@serial = v.to_i; @der = nil)
      end
      def extensions = @extensions.dup
      def extensions=(a)
        (@extensions = a.dup; @der = nil)
      end
      def add_extension(e) = (@extensions << e; @der = nil; e)
      def find_extension(oid) = @extensions.find { |e| e.oid == oid }

      def public_key
        raise CertificateError, "no public key" unless @spki
        PKey.read(@spki.to_der)
      end

      def public_key=(k)
        @spki = ASN1.decode(k.public_to_der)
        @der = nil
      end

      def signature_algorithm
        @signature_algorithm_node ? @signature_algorithm_node.value[0].ln : "NULL"
      end

      def tbs_node(alg)
        f = []
        f << ASN1::ASN1Data.new([ASN1::Integer.new(@version)], 0, :CONTEXT_SPECIFIC) if @version != 0
        f << ASN1::Integer.new(@serial)
        f << alg
        f << ASN1.decode(@issuer.to_der)
        f << ASN1::Sequence.new([Util.time_node(@not_before), Util.time_node(@not_after)])
        f << ASN1.decode(@subject.to_der)
        f << @spki
        unless @extensions.empty?
          f << ASN1::ASN1Data.new([ASN1::Sequence.new(@extensions.map { |e| ASN1.decode(e.to_der) })], 3, :CONTEXT_SPECIFIC)
        end
        ASN1::Sequence.new(f)
      end
      private :tbs_node

      def sign(key, digest)
        raise CertificateError, "no public key set" unless @spki
        raise CertificateError, "not_before/not_after not set" unless @not_before && @not_after
        alg = Util.sig_alg(key, digest)
        tbs = tbs_node(alg).to_der
        sig = key.oid == "ED25519" ? key.sign(nil, tbs) : key.sign(PKey::Util.digest_name(digest) || "SHA256", tbs)
        @signature_algorithm_node = alg
        @tbs_raw = tbs
        @signature = sig
        bs = ASN1::BitString.new(sig)
        @der = ASN1::Sequence.new([ASN1.decode(tbs), alg, bs]).to_der
        self
      end

      def verify(key)
        raise CertificateError, "not signed" unless @tbs_raw && @signature_algorithm_node
        Util.verify_sig(key, @signature_algorithm_node, @tbs_raw, @signature)
      end

      def check_private_key(key)
        public_key.public_to_der == key.public_to_der
      rescue StandardError
        false
      end

      def to_der
        @der || raise(CertificateError, "i2d_X509: certificate not signed")
      end

      def to_pem = PEM.encode("CERTIFICATE", to_der)
      alias to_s to_pem
      def ==(o) = o.is_a?(Certificate) && o.to_der == to_der
      def <=>(o) = to_der <=> o.to_der
      def inspect = "#<#{self.class}: subject=#{@subject.inspect}, issuer=#{@issuer.inspect}, serial=#{serial.inspect}, not_before=#{@not_before.inspect}, not_after=#{@not_after.inspect}>"
      def pretty_print(q) = q.text(inspect)

      def to_text
        "Certificate:\n    Data:\n        Version: #{@version + 1} (0x#{@version.to_s(16)})\n        Serial Number: #{@serial}\n" \
          "    Signature Algorithm: #{signature_algorithm}\n        Issuer: #{@issuer.to_s(Name::ONELINE)}\n" \
          "        Validity\n            Not Before: #{@not_before}\n            Not After : #{@not_after}\n" \
          "        Subject: #{@subject.to_s(Name::ONELINE)}\n"
      end

      def subject_key_identifier
        e = find_extension("subjectKeyIdentifier")
        e && ASN1.decode(e.value_der).value
      end

      def authority_key_identifier
        e = find_extension("authorityKeyIdentifier")
        k = e && ASN1.decode(e.value_der).value.find { |x| x.tag == 0 }
        k&.value
      end

      def self_issued? = @subject == @issuer
      def tbs_bytes = @tbs_raw
    end

    class StoreContext
      attr_reader :error_depth, :current_cert, :chain, :store
      attr_accessor :error, :time, :purpose, :trust, :flags

      def initialize(store, cert = nil, chain = nil)
        @store = store
        @cert = cert
        @untrusted = chain || []
        @error = V_OK
        @error_depth = 0
        @chain = []
        @time = store.time
      end

      def error_string = ERROR_STRINGS.fetch(@error, "certificate verify failed")
      def cleanup = nil
      def current_crl = nil

      # X509_verify_cert subset: build leaf -> trust anchor, checking at every step the
      # validity period, the issuer signature (7 when a same-name issuer fails it), and
      # for every issuing CA basicConstraints CA:TRUE / keyUsage keyCertSign (79) and
      # pathlen (25). The anchor's own self-signature is not checked (as OpenSSL).
      def verify
        @chain = []
        cur = @cert
        trusted = @store.certs
        depth = 0
        plen = 0 # non-self-issued intermediate CAs below the current cert
        now = @time || Time.now
        loop do
          @chain << cur
          @current_cert = cur
          @error_depth = depth
          return fail_with(V_ERR_CERT_NOT_YET_VALID) if cur.not_before && now < cur.not_before
          return fail_with(V_ERR_CERT_HAS_EXPIRED) if cur.not_after && now > cur.not_after
          if depth > 0
            e = ca_error(cur, plen)
            return fail_with(e) if e
            plen += 1 unless cur.self_issued?
          end
          return ok if cur.self_issued? && trusted.any? { |t| t == cur }
          return fail_with(V_ERR_UNABLE_TO_GET_ISSUER_CERT) if depth > 32
          cands = trusted.select { |t| t.subject == cur.issuer }
          issuer = cands.find { |t| cur.verify(t.public_key) }
          unless issuer
            if cur.self_issued?
              return fail_with(cur.verify(cur.public_key) ? (depth == 0 ? V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT : V_ERR_SELF_SIGNED_CERT_IN_CHAIN) : V_ERR_CERT_SIGNATURE_FAILURE)
            end
            ucands = @untrusted.select { |u| u != cur && u.subject == cur.issuer }
            issuer = ucands.find { |u| cur.verify(u.public_key) }
            return fail_with(V_ERR_CERT_SIGNATURE_FAILURE) if issuer.nil? && !(cands + ucands).empty?
            return fail_with(V_ERR_UNABLE_TO_GET_ISSUER_CERT_LOCALLY) unless issuer
          end
          cur = issuer
          depth += 1
        end
      end

      private

      # X509_check_ca (non-strict) + pathlen; nil when `c` may issue certificates
      def ca_error(c, plen)
        bc = c.find_extension("basicConstraints")
        ku = c.find_extension("keyUsage")
        return V_ERR_INVALID_CA if ku && !ku.value.include?("Certificate Sign")
        if bc
          return V_ERR_INVALID_CA unless bc.value.include?("CA:TRUE")
          lim = bc.value[/pathlen:(\d+)/, 1]
          return V_ERR_PATH_LENGTH_EXCEEDED if lim && plen > lim.to_i
          nil
        elsif ku || (c.version == 0 && c.self_issued?)
          nil
        else
          V_ERR_INVALID_CA
        end
      end

      def ok
        @error = V_OK
        cb = @store.verify_callback
        cb ? (cb.call(true, self) ? true : false) : true
      end

      def fail_with(code)
        @error = code
        cb = @store.verify_callback
        cb ? (cb.call(false, self) ? true : false) : false
      end
    end

    class Store
      attr_accessor :verify_callback, :flags, :purpose, :trust, :time
      attr_reader :error, :error_string, :chain

      def initialize
        @certs = []
        @files = []
        @error = V_OK
        @error_string = "ok"
        @chain = nil
      end

      def certs
        unless @files.empty?
          @files.each do |f|
            @certs.concat(Certificate.load_file(f)) rescue nil
          end
          @files.clear
        end
        @certs
      end

      # certificates added with add_cert / add_file / add_path (not the default bundle)
      def added_certs
        (@certs + @files.reject { |f| f == @default_file }.flat_map { |f| Certificate.load_file(f) rescue [] })
      end

      def set_default_paths
        f = ENV[DEFAULT_CERT_FILE_ENV] || DEFAULT_CERT_FILE
        if File.file?(f)
          @files << f
          @default_file = f
        end
        @default_paths = true
        nil
      end

      def default_paths? = @default_paths

      def add_file(f)
        raise StoreError, "X509_LOOKUP_load_file: no such file" unless File.file?(f)
        @files << f
        self
      end

      def add_path(p)
        Dir.glob(File.join(p, "*.{pem,crt}")).each { |f| @files << f }
        self
      end

      def add_cert(c)
        raise StoreError, "cert already in hash table" if certs.include?(c) && false
        @certs << c
        self
      end

      def add_crl(_) = self

      def verify(cert, chain = nil, &blk)
        cb = @verify_callback
        @verify_callback = blk if blk
        ctx = StoreContext.new(self, cert, chain)
        r = ctx.verify
        @error = ctx.error
        @error_string = ctx.error_string
        @chain = ctx.chain
        r
      ensure
        @verify_callback = cb
      end
    end

    class Attribute
      attr_accessor :oid, :value

      def initialize(oid = nil, value = nil)
        if value.nil? && oid.is_a?(String) && !oid.match?(/\A[\w.]+\z/)
          n = ASN1.decode(oid)
          @oid = n.value[0].sn
          @value = n.value[1]
        else
          @oid = oid
          @value = value
        end
      end

      def to_der = ASN1::Sequence.new([ASN1::ObjectId.new(@oid), @value]).to_der
      def ==(o) = o.is_a?(Attribute) && o.to_der == to_der
    end

    # PKCS#10 certification request
    class Request
      attr_accessor :version
      attr_reader :subject

      def initialize(arg = nil)
        @version = 0
        @subject = Name.new
        @attributes = []
        return if arg.nil?
        der = Util.to_der(arg)
        top = ASN1.decode(der)
        info, alg, sig = top.value
        @info_raw = Util.element_raw(der, 0)
        @alg = alg
        @signature = sig.value
        f = info.value
        @version = f[0].value.to_i
        @subject = Name.new(f[1].to_der)
        @spki = f[2]
        attrs = f.find { |x| x.tag_class == :CONTEXT_SPECIFIC && x.tag == 0 }
        @attributes = attrs ? attrs.value.map { |a| Attribute.new(a.to_der) } : []
        @der = der
      rescue ASN1::ASN1Error, NoMethodError, TypeError => e
        raise RequestError, "PEM_read_bio_X509_REQ: #{e.message}"
      end

      def subject=(n)
        (@subject = n; @der = nil)
      end

      def public_key
        raise RequestError, "X509_REQ_get_pubkey: no public key" unless @spki
        PKey.read(@spki.to_der)
      end

      def public_key=(k)
        @spki = ASN1.decode(k.public_to_der)
        @der = nil
      end

      def attributes = @attributes.dup
      def attributes=(a)
        (@attributes = a.dup; @der = nil)
      end
      def add_attribute(a) = (@attributes << a; @der = nil; a)

      def signature_algorithm = @alg ? @alg.value[0].ln : "NULL"

      def info_node
        ASN1::Sequence.new([ASN1::Integer.new(@version), ASN1.decode(@subject.to_der), @spki,
                            ASN1::ASN1Data.new(@attributes.map { |a| ASN1.decode(a.to_der) }, 0, :CONTEXT_SPECIFIC)])
      end
      private :info_node

      def sign(key, digest)
        raise RequestError, "no public key set" unless @spki
        @alg = Util.sig_alg(key, digest)
        @info_raw = info_node.to_der
        @signature = key.oid == "ED25519" ? key.sign(nil, @info_raw) : key.sign(PKey::Util.digest_name(digest) || "SHA256", @info_raw)
        @der = ASN1::Sequence.new([ASN1.decode(@info_raw), @alg, ASN1::BitString.new(@signature)]).to_der
        self
      end

      def verify(key)
        raise RequestError, "not signed" unless @info_raw && @alg
        ok_type = case @alg.value[0].ln
                  when /WithRSAEncryption\z/, "rsassaPss" then key.is_a?(PKey::RSA)
                  when /\Aecdsa-with-/ then key.is_a?(PKey::EC)
                  else true
                  end
        raise RequestError, "wrong public key type" unless ok_type
        Util.verify_sig(key, @alg, @info_raw, @signature)
      end

      def to_der = (@der || raise(RequestError, "i2d_X509_REQ: request not signed"))
      def to_pem = PEM.encode("CERTIFICATE REQUEST", to_der)
      alias to_s to_pem
      def to_text = "Certificate Request:\n    Data:\n        Version: #{@version + 1} (0x#{@version.to_s(16)})\n        Subject: #{@subject.to_s(Name::ONELINE)}\n"
    end

    class CRL
      def initialize(*) = raise(CRLError, "X509::CRL is not supported by jdruby's OpenSSL")
    end
  end
end
