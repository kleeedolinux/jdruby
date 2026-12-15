# frozen_string_literal: true
# jdruby: OpenSSL::PKey (RSA, EC, Ed25519) in Ruby. RSA arithmetic is Integer#pow;
# EC / Ed25519 primitives and prime generation are OpenSSL::JDPK (openssl_pk.rs).
# Formats: PKCS#1, SEC1, PKCS#8 (plain and PBES2-encrypted), SPKI, traditional
# encrypted PEM (Proc-Type/DEK-Info), DER and PEM.
module OpenSSL
  module PEM
    module_function

    def decode_all(s)
      s.to_s.scan(/-----BEGIN ([A-Z0-9 ]+)-----\r?\n(.*?)-----END \1-----/m).map do |label, body|
        headers = {}
        lines = body.lines
        while (l = lines.first) && l =~ /\A([\w-]+): ?(.*)\r?\n?\z/
          headers[$1] = $2.strip
          lines.shift
        end
        lines.shift if lines.first&.strip&.empty?
        [label, lines.join.unpack1("m"), headers]
      end
    end

    def encode(label, der, headers = nil)
      h = headers ? headers.map { |k, v| "#{k}: #{v}\n" }.join + "\n" : ""
      "-----BEGIN #{label}-----\n#{h}#{[der].pack('m0').scan(/.{1,64}/).join("\n")}\n-----END #{label}-----\n"
    end

    def pem?(s) = s.is_a?(String) && s.include?("-----BEGIN ")

    # EVP_BytesToKey(MD5, count 1)
    def bytes_to_key(pass, salt, len)
      out = "".b
      prev = "".b
      while out.bytesize < len
        prev = OpenSSL::Digest.digest("MD5", prev + pass.b + salt)
        out << prev
      end
      out.byteslice(0, len)
    end
  end

  module PKey
    class PKeyError < OpenSSLError; end
    class RSAError < PKeyError; end
    class ECError < PKeyError; end
    class DSAError < PKeyError; end
    class DHError < PKeyError; end

    module Util
      module_function

      def digest_name(d)
        return nil if d.nil?
        n = d.is_a?(OpenSSL::Digest) ? d.name : d.to_s
        n.upcase.delete("-")
      end

      def digest_of(d, data) = OpenSSL::Digest.digest(digest_name(d) || "SHA256", data.to_s)

      def seq(*a) = ASN1::Sequence.new(a)
      def int(n) = ASN1::Integer.new(n.to_i)
      def oid(o) = ASN1::ObjectId.new(o)
      def octet(s) = ASN1::OctetString.new(s)
      def bits(s) = ASN1::BitString.new(s)

      def read_input(s)
        s = s.read if s.respond_to?(:read)
        s = s.to_der if s.respond_to?(:to_der) && !s.is_a?(String)
        s.to_s
      end

      def passphrase(pass, blk)
        pass = blk.call(false) if pass.nil? && blk
        pass
      end

      def spki(alg, pub) = seq(alg, bits(pub)).to_der

      def pkcs8(alg, priv) = seq(int(0), alg, octet(priv)).to_der

      # PBES2 (PBKDF2-HMAC-SHA256, AES-256-CBC), as OpenSSL 3 writes by default
      def encrypt_pkcs8(der, cipher, pass)
        cname = cipher.is_a?(OpenSSL::Cipher) ? cipher.name : cipher.to_s
        c = OpenSSL::Cipher.new(cname)
        c.encrypt
        salt = OpenSSL::Random.random_bytes(8)
        iv = c.random_iv
        iter = 2048
        c.key = OpenSSL::KDF.pbkdf2_hmac(pass.to_s, salt: salt, iterations: iter, length: c.key_len, hash: "SHA256")
        enc = c.update(der) + c.final
        kdf = seq(oid("PBKDF2"), seq(octet(salt), int(iter), seq(oid("hmacWithSHA256"), ASN1::Null.new(nil))))
        alg = seq(oid("PBES2"), seq(kdf, seq(oid(c.name.downcase.sub(/\Aaes-(\d+)-cbc\z/, 'AES-\1-CBC')), octet(iv))))
        seq(alg, octet(enc)).to_der
      end

      def decrypt_pkcs8(der, pass)
        raise PKeyError, "Could not parse PKey: no passphrase" if pass.nil?
        n = ASN1.decode(der)
        alg, enc = n.value
        raise PKeyError, "unsupported encryption" unless alg.value[0].oid == ASN1.oid_of("PBES2")
        kdf, enc_scheme = alg.value[1].value
        raise PKeyError, "unsupported kdf" unless kdf.value[0].oid == ASN1.oid_of("PBKDF2")
        kp = kdf.value[1].value
        salt = kp[0].value
        iter = kp[1].value.to_i
        # an attacker-supplied key file must not pin the CPU: cap PBKDF2 work (OpenSSL 3 has no cap)
        raise PKeyError, "Could not parse PKey: PBKDF2 iteration count out of range" unless (1..10_000_000).cover?(iter)
        prf = kp.find { |x| x.is_a?(ASN1::Sequence) }
        h = prf ? prf.value[0].sn.sub("hmacWith", "") : "SHA1"
        cname = enc_scheme.value[0].sn
        iv = enc_scheme.value[1].value
        c = OpenSSL::Cipher.new(cname)
        c.decrypt
        c.key = OpenSSL::KDF.pbkdf2_hmac(pass.to_s, salt: salt, iterations: iter, length: c.key_len, hash: h)
        c.iv = iv
        begin
          c.update(enc.value) + c.final
        rescue OpenSSL::Cipher::CipherError
          raise PKeyError, "Could not parse PKey: bad decrypt"
        end
      end

      def decrypt_legacy(der, headers, pass)
        raise PKeyError, "Could not parse PKey: no passphrase" if pass.nil?
        cname, ivhex = headers["DEK-Info"].split(",")
        iv = [ivhex].pack("H*")
        c = OpenSSL::Cipher.new(cname)
        c.decrypt
        c.key = PEM.bytes_to_key(pass.to_s, iv.byteslice(0, 8), c.key_len)
        c.iv = iv
        c.update(der) + c.final
      rescue OpenSSL::Cipher::CipherError
        raise PKeyError, "Could not parse PKey: bad decrypt"
      end

      def encrypt_legacy(label, der, cipher, pass)
        cname = cipher.is_a?(OpenSSL::Cipher) ? cipher.name : cipher.to_s
        c = OpenSSL::Cipher.new(cname)
        c.encrypt
        iv = c.random_iv
        c.key = PEM.bytes_to_key(pass.to_s, iv.byteslice(0, 8), c.key_len)
        enc = c.update(der) + c.final
        PEM.encode(label, enc, { "Proc-Type" => "4,ENCRYPTED", "DEK-Info" => "#{c.name.upcase},#{iv.unpack1('H*').upcase}" })
      end

      # -> a PKey from DER of any supported structure, or nil
      def from_der(der)
        n = ASN1.decode(der)
        v = n.value
        return nil unless v.is_a?(Array)
        if v[0].is_a?(ASN1::Sequence) && v[1].is_a?(ASN1::BitString) && v.size == 2 # SPKI
          from_spki(v[0], v[1].value)
        elsif v[0].is_a?(ASN1::Integer) && v[1].is_a?(ASN1::Sequence) && v[2].is_a?(ASN1::OctetString) # PKCS8
          from_pkcs8(v[1], v[2].value)
        elsif v.size == 9 && v.all?(ASN1::Integer) # PKCS1 private
          RSA.send(:from_ints, *v[1, 8].map { |x| x.value.to_i })
        elsif v.size == 2 && v.all?(ASN1::Integer) # PKCS1 public
          RSA.send(:from_ints, v[0].value.to_i, v[1].value.to_i)
        elsif v[0].is_a?(ASN1::Integer) && v[0].value == 1 && v[1].is_a?(ASN1::OctetString) # SEC1
          EC.send(:from_sec1, n, nil)
        end
      rescue ASN1::ASN1Error, NoMethodError, TypeError
        nil
      end

      def from_spki(alg, pub)
        case alg.value[0].oid
        when ASN1.oid_of("rsaEncryption")
          r = ASN1.decode(pub).value
          RSA.send(:from_ints, r[0].value.to_i, r[1].value.to_i)
        when ASN1.oid_of("id-ecPublicKey")
          EC.send(:from_parts, alg.value[1].sn, nil, pub)
        when ASN1.oid_of("ED25519")
          Ed25519.make(nil, pub)
        else raise PKeyError, "unsupported public key algorithm #{alg.value[0].sn}"
        end
      end

      def from_pkcs8(alg, priv)
        case alg.value[0].oid
        when ASN1.oid_of("rsaEncryption")
          r = ASN1.decode(priv).value
          RSA.send(:from_ints, *r[1, 8].map { |x| x.value.to_i })
        when ASN1.oid_of("id-ecPublicKey")
          EC.send(:from_sec1, ASN1.decode(priv), alg.value[1].sn)
        when ASN1.oid_of("ED25519")
          Ed25519.make(ASN1.decode(priv).value, nil)
        else raise PKeyError, "unsupported private key algorithm #{alg.value[0].sn}"
        end
      end

      def parse(input, pass, blk)
        s = read_input(input)
        if PEM.pem?(s)
          PEM.decode_all(s).each do |label, der, headers|
            k = case label
                when "ENCRYPTED PRIVATE KEY"
                  pw = passphrase(pass, blk)
                  from_der(decrypt_pkcs8(der, pw))
                when "RSA PRIVATE KEY", "EC PRIVATE KEY", "PRIVATE KEY", "PUBLIC KEY", "RSA PUBLIC KEY"
                  der = decrypt_legacy(der, headers, passphrase(pass, blk)) if headers["Proc-Type"].to_s.include?("ENCRYPTED")
                  from_der(der)
                when "CERTIFICATE"
                  X509::Certificate.new(der).public_key rescue nil
                end
            return k if k
          end
          nil
        else
          from_der(s.b)
        end
      end

      # MGF1
      def mgf1(hname, seed, len)
        out = "".b
        i = 0
        while out.bytesize < len
          out << OpenSSL::Digest.digest(hname, seed + [i].pack("N"))
          i += 1
        end
        out.byteslice(0, len)
      end

      # OpenSSL's print_labeled_buf: 15 bytes per line, 4-space indent, ':'-joined
      def hex_block(label, bytes)
        rows = bytes.bytes.map { |b| format("%02x", b) }.each_slice(15).map { |r| "    " + r.join(":") }
        "#{label}:\n" + rows.join(":\n") + "\n"
      end

      def bn_bytes(n)
        s = n.to_bn_bytes
        s.getbyte(0).to_i & 0x80 != 0 ? "\0".b + s : s
      end

      def xor(a, b)
        a.bytes.zip(b.bytes).map { |x, y| x ^ y }.pack("C*")
      end
    end

    def self.read(input, pass = nil, &blk)
      k = Util.parse(input, pass, blk)
      raise PKeyError, "Could not parse PKey: unsupported" unless k
      k
    end

    def self.generate_key(alg, opts = {})
      alg = alg.oid if alg.is_a?(PKey)
      case alg.to_s.upcase
      when "RSA" then RSA.generate((opts["rsa_keygen_bits"] || opts[:rsa_keygen_bits] || 2048).to_i, (opts["rsa_keygen_pubexp"] || opts[:rsa_keygen_pubexp] || 65537).to_i)
      when "EC" then EC.generate(opts["ec_paramgen_curve"] || opts[:ec_paramgen_curve] || raise(PKeyError, "EVP_PKEY_keygen: no curve"))
      when "ED25519" then Ed25519.make(JDPK.random(32), nil)
      else raise PKeyError, "EVP_PKEY_CTX_new_from_name: unsupported algorithm (#{alg})"
      end
    end

    def self.generate_parameters(alg, opts = {})
      raise PKeyError, "EVP_PKEY_paramgen: unsupported (#{alg})" unless alg.to_s.upcase == "EC"
      EC.new(opts["ec_paramgen_curve"] || opts[:ec_paramgen_curve])
    end

    def self.new_raw_private_key(alg, key)
      raise PKeyError, "EVP_PKEY_new_raw_private_key: unsupported algorithm" unless alg.to_s.upcase == "ED25519"
      raise PKeyError, "EVP_PKEY_new_raw_private_key: invalid key length" unless key.bytesize == 32
      Ed25519.make(key.b, nil)
    end

    def self.new_raw_public_key(alg, key)
      raise PKeyError, "EVP_PKEY_new_raw_public_key: unsupported algorithm" unless alg.to_s.upcase == "ED25519"
      raise PKeyError, "EVP_PKEY_new_raw_public_key: invalid key length" unless key.bytesize == 32
      Ed25519.make(nil, key.b)
    end

    class PKey
      def initialize(*)
        raise TypeError, "OpenSSL::PKey::PKey can't be instantiated directly" if instance_of?(PKey)
      end

      def inspect = "#<#{self.class}:0x#{object_id.to_s(16)} oid=#{oid}>"
      def public_to_pem = PEM.encode("PUBLIC KEY", public_to_der)
      def private_to_pem(cipher = nil, pass = nil, &blk)
        der = private_to_der
        return PEM.encode("PRIVATE KEY", der) unless cipher
        PEM.encode("ENCRYPTED PRIVATE KEY", Util.encrypt_pkcs8(der, cipher, Util.passphrase(pass, blk)))
      end
      def private_to_der(cipher = nil, pass = nil, &blk)
        der = pkcs8_der
        cipher ? Util.encrypt_pkcs8(der, cipher, Util.passphrase(pass, blk)) : der
      end

      def compare?(other)
        raise TypeError, "cannot compare different key types" unless other.oid == oid
        other.public_to_der == public_to_der
      end

      def derive(peer)
        raise PKeyError, "EVP_PKEY_derive: operation not supported" unless respond_to?(:dh_compute_key)
        dh_compute_key(peer.public_key)
      end

      def sign_raw(digest, data, opts = nil) = raise(PKeyError, "sign_raw not supported")
      def to_text = raise(NotImplementedError, "PKey#to_text not supported by jdruby")
    end

    # Ed25519 keys are plain OpenSSL::PKey::PKey objects in CRuby
    module Ed25519
      def self.make(priv, pub)
        k = PKey.allocate
        k.extend(self)
        pub ||= JDPK.ed_public(priv)
        k.instance_variable_set(:@priv, priv)
        k.instance_variable_set(:@pub, pub)
        k
      end

      def oid = "ED25519"
      def private? = !@priv.nil?
      def public? = true
      def raw_private_key = (@priv || raise(PKeyError, "EVP_PKEY_get_raw_private_key: not a private key"))
      def raw_public_key = @pub
      def public_to_der = Util.spki(Util.seq(Util.oid("ED25519")), @pub)
      def pkcs8_der
        raise PKeyError, "not a private key" unless @priv
        Util.pkcs8(Util.seq(Util.oid("ED25519")), Util.octet(@priv).to_der)
      end
      def sign(digest, data, opts = nil)
        raise PKeyError, "EVP_DigestSignInit: invalid digest" if digest
        raise PKeyError, "EVP_DigestSign: not a private key" unless @priv
        JDPK.ed_sign(@priv, data.to_s)
      end
      def verify(digest, sig, data, opts = nil)
        raise PKeyError, "EVP_DigestVerifyInit: invalid digest" if digest
        JDPK.ed_verify(@pub, data.to_s, sig.to_s)
      end
      def public_key = Ed25519.make(nil, @pub)
    end

    class RSA < PKey
      PKCS1_PADDING = 1
      SSLV23_PADDING = 2
      NO_PADDING = 3
      PKCS1_OAEP_PADDING = 4

      DIGEST_INFO = {
        "MD5" => "3020300c06082a864886f70d020505000410", "SHA1" => "3021300906052b0e03021a05000414",
        "SHA224" => "302d300d06096086480165030402040500041c", "SHA256" => "3031300d060960864801650304020105000420",
        "SHA384" => "3041300d060960864801650304020205000430", "SHA512" => "3051300d060960864801650304020305000440",
        "RIPEMD160" => "3021300906052b2403020105000414",
        "SHA512224" => "302d300d06096086480165030402050500041c", "SHA512256" => "3031300d060960864801650304020605000420",
        "SHA3224" => "302d300d06096086480165030402070500041c", "SHA3256" => "3031300d060960864801650304020805000420",
        "SHA3384" => "3041300d060960864801650304020905000430", "SHA3512" => "3051300d060960864801650304020a05000440",
      }.transform_values { |h| [h].pack("H*") }.freeze

      # key generation and every RSA operation run in Rust (openssl_rsa.rs, RustCrypto
      # `rsa`: constant-time bignums, blinding, CRT fault check); Ruby holds the numbers
      # for #params / DER export only.
      def self.generate(bits, e = 65537)
        bits = bits.to_i
        raise PKeyError, "EVP_PKEY_keygen: invalid key size" if bits < 512
        k = from_ints(*JDPK.rsa_generate(bits, e.to_i))
        yield(1, 0) if block_given?
        k
      end

      def self.from_ints(n, e, d = nil, p = nil, q = nil, dmp1 = nil, dmq1 = nil, iqmp = nil)
        k = allocate
        k.instance_variable_set(:@k, { n: n, e: e, d: d, p: p, q: q, dmp1: dmp1, dmq1: dmq1, iqmp: iqmp })
        k
      end
      private_class_method :from_ints

      def initialize(arg = nil, pass = nil, &blk)
        @k = {}
        return if arg.nil?
        if arg.is_a?(::Integer)
          @k = self.class.generate(arg, pass || 65537).instance_variable_get(:@k)
          return
        end
        k = Util.parse(arg, pass, blk)
        raise RSAError, "Neither PUB key nor PRIV key" unless k.is_a?(RSA)
        @k = k.instance_variable_get(:@k)
      end

      def initialize_copy(o) = (@k = o.instance_variable_get(:@k).dup; @h = nil; self)

      # the Rust key handle (validated; private part zeroized when collected)
      def __h
        @h ||= JDPK.rsa_key(@k[:n], @k[:e], @k[:d], @k[:p], @k[:q])
      end
      private :__h

      %i[n e d p q dmp1 dmq1 iqmp].each do |f|
        define_method(f) { (v = @k[f]) && BN.new(v) }
      end

      def oid = "rsaEncryption"
      def public? = !@k[:n].nil?
      def private? = !@k[:d].nil?
      def public_key = RSA.send(:from_ints, @k[:n], @k[:e])
      def params = %i[n e d p q dmp1 dmq1 iqmp].to_h { |f| [f.to_s, BN.new(@k[f] || 0)] }
      def set_key(n, e, d) = (@h = nil; @k.merge!(n: n&.to_i, e: e&.to_i, d: d&.to_i); self)
      def set_factors(p, q) = (@h = nil; @k.merge!(p: p&.to_i, q: q&.to_i); self)
      def set_crt_params(a, b, c) = (@h = nil; @k.merge!(dmp1: a&.to_i, dmq1: b&.to_i, iqmp: c&.to_i); self)
      def check_key
        __h
        true
      rescue RSAError
        raise RSAError, "EVP_PKEY_check: invalid key"
      end

      def pkcs1_der
        if private?
          Util.seq(*[0, *%i[n e d p q dmp1 dmq1 iqmp].map { |f| @k[f] || 0 }].map { |x| Util.int(x) }).to_der
        else
          Util.seq(Util.int(@k[:n]), Util.int(@k[:e])).to_der
        end
      end
      private :pkcs1_der

      def alg = Util.seq(Util.oid("rsaEncryption"), ASN1::Null.new(nil))
      private :alg
      def public_to_der = Util.spki(alg, Util.seq(Util.int(@k[:n]), Util.int(@k[:e])).to_der)
      def pkcs8_der
        raise RSAError, "not a private key" unless private?
        Util.pkcs8(alg, pkcs1_der)
      end

      def to_der = private? ? pkcs1_der : public_to_der

      def export(cipher = nil, pass = nil, &blk)
        return public_to_pem unless private?
        return PEM.encode("RSA PRIVATE KEY", pkcs1_der) unless cipher
        Util.encrypt_legacy("RSA PRIVATE KEY", pkcs1_der, cipher, Util.passphrase(pass, blk))
      end
      alias to_pem export
      alias to_s export

      def size_bytes = (@k[:n].bit_length + 7) / 8
      private :size_bytes

      def to_text
        bits = @k[:n].bit_length
        e = @k[:e]
        unless private?
          return "Public-Key: (#{bits} bit)\n" + Util.hex_block("Modulus", Util.bn_bytes(@k[:n])) + "Exponent: #{e} (0x#{e.to_s(16)})\n"
        end
        s = +"Private-Key: (#{bits} bit, 2 primes)\n"
        s << Util.hex_block("modulus", Util.bn_bytes(@k[:n]))
        s << "publicExponent: #{e} (0x#{e.to_s(16)})\n"
        { "privateExponent" => :d, "prime1" => :p, "prime2" => :q, "exponent1" => :dmp1, "exponent2" => :dmq1, "coefficient" => :iqmp }.each do |l, f|
          s << Util.hex_block(l, Util.bn_bytes(@k[f].to_i))
        end
        s
      end

      def need_private!(msg = "private key needed.")
        raise RSAError, msg unless private?
      end
      private :need_private!

      def public_encrypt(data, padding = PKCS1_PADDING)
        JDPK.rsa_public_encrypt(__h, data.to_s.b, padding_code(padding), "SHA1", "SHA1", nil)
      end

      def private_decrypt(data, padding = PKCS1_PADDING)
        need_private!
        JDPK.rsa_private_decrypt(__h, data.to_s.b, padding_code(padding), "SHA1", "SHA1", nil)
      end

      def private_encrypt(data, padding = PKCS1_PADDING)
        need_private!
        raise RSAError, "unknown padding type" unless [PKCS1_PADDING, NO_PADDING].include?(padding)
        JDPK.rsa_private_encrypt(__h, data.to_s.b, padding)
      end

      def public_decrypt(data, padding = PKCS1_PADDING)
        raise RSAError, "unknown padding type" unless [PKCS1_PADDING, NO_PADDING].include?(padding)
        JDPK.rsa_public_decrypt(__h, data.to_s.b, padding)
      end

      def padding_code(p)
        raise RSAError, "unknown padding type" unless [PKCS1_PADDING, NO_PADDING, PKCS1_OAEP_PADDING].include?(p)
        p
      end
      private :padding_code

      def oaep_args(o)
        h = Util.digest_name(o["rsa_oaep_md"] || "SHA1")
        [h, Util.digest_name(o["rsa_mgf1_md"]) || h, o["rsa_oaep_label"]&.to_s&.b]
      end
      private :oaep_args

      def encrypt(data, opts = nil)
        o = (opts || {}).transform_keys(&:to_s)
        case o["rsa_padding_mode"]
        when nil, "pkcs1" then public_encrypt(data)
        when "none" then public_encrypt(data, NO_PADDING)
        when "oaep" then evp { JDPK.rsa_public_encrypt(__h, data.to_s.b, PKCS1_OAEP_PADDING, *oaep_args(o)) }
        else raise PKeyError, "unsupported padding"
        end
      end

      def decrypt(data, opts = nil)
        o = (opts || {}).transform_keys(&:to_s)
        case o["rsa_padding_mode"]
        when nil, "pkcs1" then private_decrypt(data)
        when "none" then private_decrypt(data, NO_PADDING)
        when "oaep"
          need_private!
          evp { JDPK.rsa_private_decrypt(__h, data.to_s.b, PKCS1_OAEP_PADDING, *oaep_args(o)) }
        else raise PKeyError, "unsupported padding"
        end
      end

      def digest_info(h, data)
        (DIGEST_INFO[h] || raise(PKeyError, "unsupported digest #{h}")) + OpenSSL::Digest.digest(h, data.to_s)
      end
      private :digest_info

      def sign(digest, data, opts = nil)
        o = (opts || {}).transform_keys(&:to_s)
        h = Util.digest_name(digest) || "SHA256"
        if o["rsa_padding_mode"] == "pss"
          salt = o["rsa_pss_saltlen"]
          salt = salt.to_s == "digest" || salt.nil? ? :digest : (salt.to_s == "max" ? :max : salt.to_i)
          return sign_pss(h, data, salt_length: salt, mgf1_hash: o["rsa_mgf1_md"] || h)
        end
        raise ArgumentError, "Private key is needed." unless private?
        JDPK.rsa_private_encrypt(__h, digest_info(h, data), PKCS1_PADDING)
      end

      def verify(digest, sig, data, opts = nil)
        o = (opts || {}).transform_keys(&:to_s)
        h = Util.digest_name(digest) || "SHA256"
        if o["rsa_padding_mode"] == "pss"
          salt = o["rsa_pss_saltlen"]
          salt = salt.nil? || salt.to_s == "auto" ? :auto : (salt.to_s == "digest" ? :digest : (salt.to_s == "max" ? :max : salt.to_i))
          return pss_verify(h, sig, data, salt, o["rsa_mgf1_md"] || h)
        end
        JDPK.rsa_verify_pkcs1(__h, digest_info(h, data), sig.to_s.b)
      end

      def pss_salt_code(sl)
        case sl
        when :digest, "digest" then -1
        when :max, "max" then -2
        when :auto, "auto" then -3
        else
          n = sl.to_i
          raise PKeyError, "EVP_PKEY_CTX_set_rsa_pss_saltlen: invalid salt length" if n < 0
          n
        end
      end
      private :pss_salt_code

      def sign_pss(digest, data, salt_length:, mgf1_hash:)
        raise PKeyError, "EVP_DigestSign: not a private key" unless private?
        h = Util.digest_name(digest)
        JDPK.rsa_sign_pss(__h, h, OpenSSL::Digest.digest(h, data.to_s), pss_salt_code(salt_length), Util.digest_name(mgf1_hash))
      end

      def verify_pss(digest, sig, data, salt_length:, mgf1_hash:)
        raise TypeError, "salt_length must be :auto, :digest or an Integer" if [:max, "max"].include?(salt_length)
        pss_verify(digest, sig, data, salt_length, mgf1_hash)
      end

      def evp
        yield
      rescue RSAError => e
        raise PKeyError, e.message
      end
      private :evp

      def pss_verify(digest, sig, data, salt_length, mgf1_hash)
        h = Util.digest_name(digest)
        JDPK.rsa_verify_pss(__h, h, OpenSSL::Digest.digest(h, data.to_s), sig.to_s.b, pss_salt_code(salt_length), Util.digest_name(mgf1_hash))
      end
    end

    class DSA < PKey
      def initialize(*) = raise(DSAError, "DSA keys are not supported by jdruby's OpenSSL")
      def self.generate(*) = new
    end

    class DH < PKey
      def initialize(*) = raise(DHError, "DH keys are not supported by jdruby's OpenSSL")
    end

    class EC < PKey
      NAMED_CURVE = 1
      EXPLICIT_CURVE = 0

      CURVES = {
        "prime256v1" => { bits: 256, order: 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551,
                          desc: "X9.62/SECG curve over a 256 bit prime field", nist: "P-256" },
        "secp384r1" => { bits: 384, order: 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFC7634D81F4372DDF581A0DB248B0A77AECEC196ACCC52973,
                         desc: "NIST/SECG curve over a 384 bit prime field", nist: "P-384" },
      }.freeze
      ALIASES = { "P-256" => "prime256v1", "secp256r1" => "prime256v1", "P-384" => "secp384r1" }.freeze

      def self.curve_name(n)
        n = n.to_s
        n = ALIASES.fetch(n, n)
        raise ECError, "unknown curve name (#{n})" unless CURVES.key?(n)
        n
      end

      def self.builtin_curves = CURVES.map { |k, v| [k, v[:desc]] }

      def self.generate(curve)
        curve = curve.curve_name if curve.is_a?(Group)
        c = curve_name(curve)
        from_parts(c, JDPK.ec_generate(c), nil)
      end

      def self.from_parts(curve, priv, pub)
        k = allocate
        c = curve_name(curve)
        pub = pub ? JDPK.ec_point(c, pub, false) : (priv && JDPK.ec_public(c, priv))
        k.instance_variable_set(:@curve, c)
        k.instance_variable_set(:@priv, priv)
        k.instance_variable_set(:@pub, pub)
        k
      end
      private_class_method :from_parts

      def self.from_sec1(node, curve)
        v = node.value
        priv = v[1].value
        params = v.find { |x| x.tag_class == :CONTEXT_SPECIFIC && x.tag == 0 }
        pubn = v.find { |x| x.tag_class == :CONTEXT_SPECIFIC && x.tag == 1 }
        curve = params.value[0].sn if params
        pub = pubn && pubn.value[0].value
        bytes = CURVES[curve_name(curve)][:bits] / 8
        priv = priv.rjust(bytes, "\0".b) if priv.bytesize < bytes
        from_parts(curve, priv, pub)
      end
      private_class_method :from_sec1

      def initialize(arg = nil, pass = nil, &blk)
        return if arg.nil?
        if arg.is_a?(Group)
          @curve = arg.curve_name
          return
        end
        if arg.is_a?(String) && !PEM.pem?(arg) && (CURVES.key?(arg) || ALIASES.key?(arg))
          @curve = EC.curve_name(arg)
          return
        end
        k = Util.parse(arg, pass, blk)
        raise ECError, "invalid curve name" unless k.is_a?(EC)
        @curve = k.instance_variable_get(:@curve)
        @priv = k.instance_variable_get(:@priv)
        @pub = k.instance_variable_get(:@pub)
      end

      def oid = "id-ecPublicKey"
      def group = (@curve && Group.new(@curve))
      def group=(g)
        (@curve = g.curve_name)
      end
      def private_key = (@priv && BN.new(::Integer.from_bn_bytes(@priv)))
      def private_key=(bn)
        @priv = bn.to_i.to_bn_bytes(CURVES[@curve][:bits] / 8)
        @pub ||= JDPK.ec_public(@curve, @priv)
      end
      def public_key = (@pub && Point.new(group, @pub))
      def public_key=(pt)
        (@pub = JDPK.ec_point(@curve, pt.to_octet_string(:uncompressed), false))
      end
      def private? = !@priv.nil?
      alias private_key? private?
      def public? = !@pub.nil?
      alias public_key? public?
      def check_key = (raise(ECError, "EC_KEY_check_key: no public key") unless @pub; true)
      def generate_key! = raise(ECError, "pkeys are immutable on OpenSSL 3.0")
      alias generate_key generate_key!

      def curve_oid = Util.oid(@curve)
      private :curve_oid
      def alg = Util.seq(Util.oid("id-ecPublicKey"), curve_oid)
      private :alg
      def public_to_der = Util.spki(alg, @pub)
      def sec1_der(with_params = true)
        a = [Util.int(1), Util.octet(@priv)]
        a << ASN1::ASN1Data.new([curve_oid], 0, :CONTEXT_SPECIFIC) if with_params
        a << ASN1::ASN1Data.new([Util.bits(@pub)], 1, :CONTEXT_SPECIFIC)
        Util.seq(*a).to_der
      end
      private :sec1_der
      def pkcs8_der
        raise ECError, "not a private key" unless @priv
        Util.pkcs8(alg, sec1_der(false))
      end

      def to_text
        c = CURVES[@curve]
        s = +"#{@priv ? 'Private' : 'Public'}-Key: (#{c[:bits]} bit)\n"
        s << Util.hex_block("priv", ::Integer.from_bn_bytes(@priv).to_bn_bytes.rjust((c[:bits] + 7) / 8, "\0".b)) if @priv
        s << Util.hex_block("pub", @pub) if @pub
        s << "ASN1 OID: #{@curve}\n"
        s << "NIST CURVE: #{c[:nist]}\n" if c[:nist]
        s
      end

      def to_der = @priv ? sec1_der : public_to_der
      def export(cipher = nil, pass = nil, &blk)
        return public_to_pem unless @priv
        return PEM.encode("EC PRIVATE KEY", sec1_der) unless cipher
        Util.encrypt_legacy("EC PRIVATE KEY", sec1_der, cipher, Util.passphrase(pass, blk))
      end
      alias to_pem export

      def dsa_sign_asn1(data)
        raise ECError, "Private EC key needed!" unless @priv
        JDPK.ec_sign(@curve, @priv, data.to_s)
      end

      def dsa_verify_asn1(data, sig)
        raise ECError, "no public key" unless @pub
        JDPK.ec_verify(@curve, @pub, data.to_s, sig.to_s)
      end

      def sign(digest, data, opts = nil)
        raise PKeyError, "EVP_DigestSign: not a private key" unless @priv
        dsa_sign_asn1(Util.digest_of(digest, data))
      end

      def verify(digest, sig, data, opts = nil) = dsa_verify_asn1(Util.digest_of(digest, data), sig)

      def dh_compute_key(point)
        raise ECError, "Private EC key needed!" unless @priv
        JDPK.ec_dh(@curve, @priv, point.to_octet_string(:uncompressed))
      end

      class Group
        class Error < OpenSSLError; end
        attr_reader :curve_name
        attr_accessor :point_conversion_form, :asn1_flag

        def initialize(arg, *rest)
          if arg.is_a?(Group)
            @curve_name = arg.curve_name
          elsif arg.is_a?(String) && (CURVES.key?(arg) || ALIASES.key?(arg))
            @curve_name = EC.curve_name(arg)
          elsif arg.is_a?(String)
            der = PEM.pem?(arg) ? PEM.decode_all(arg).first[1] : arg
            @curve_name = EC.curve_name(ASN1.decode(der).sn)
          else
            raise Error, "unsupported EC group"
          end
          @point_conversion_form = :uncompressed
          @asn1_flag = NAMED_CURVE
        rescue ECError, ASN1::ASN1Error
          raise Error, "unknown curve name (#{arg})"
        end

        def degree = CURVES[@curve_name][:bits]
        def order = BN.new(CURVES[@curve_name][:order])
        def cofactor = BN.new(1)
        def generator = Point.new(self, JDPK.ec_public(@curve_name, 1.to_bn_bytes(degree / 8)))
        def ==(o) = o.is_a?(Group) && o.curve_name == @curve_name
        alias eql? ==
        def to_der = ASN1::ObjectId.new(@curve_name).to_der
        def to_pem = PEM.encode("EC PARAMETERS", to_der)
        def inspect = "#<OpenSSL::PKey::EC::Group #{@curve_name}>"
      end

      class Point
        class Error < OpenSSLError; end
        attr_reader :group

        def initialize(group, enc = nil)
          @group = group.is_a?(Group) ? group : Group.new(group)
          enc = enc.to_s(2) if enc.is_a?(BN)
          raise Error, "invalid encoding" unless enc
          @enc = JDPK.ec_point(@group.curve_name, enc.b, false)
        rescue PKeyError
          raise Error, "invalid encoding"
        end

        def to_octet_string(form = :uncompressed)
          case form
          when :uncompressed then @enc.dup
          when :compressed then JDPK.ec_point(@group.curve_name, @enc, true)
          when :hybrid
            s = @enc.dup
            s.setbyte(0, 6 | (s.getbyte(-1) & 1))
            s
          else raise ArgumentError, "unsupported point conversion form: #{form.inspect}"
          end
        end

        def to_bn(form = :uncompressed) = BN.new(to_octet_string(form), 2)
        def ==(o) = o.is_a?(Point) && o.group == @group && o.to_octet_string == @enc
        alias eql? ==
        def on_curve? = true
        def infinity? = false
        def mul(bn, *rest)
          raise Error, "Point#mul supports only multiplying the generator" unless rest.empty? && self == @group.generator
          Point.new(@group, JDPK.ec_public(@group.curve_name, bn.to_i.to_bn_bytes(@group.degree / 8)))
        end
      end
    end
  end
end
