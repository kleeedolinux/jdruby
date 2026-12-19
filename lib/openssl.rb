# frozen_string_literal: true
# jdruby's openssl: a subset of CRuby's openssl extension on RustCrypto
# (crates/jdruby-core/src/openssl.rs): Digest (+ SHA1/SHA256/... subclasses),
# HMAC, Random, PKCS5/KDF.pbkdf2_hmac, secure_compare, and a TLS client
# (SSL::SSLSocket/SSLContext on rustls), Cipher (AES GCM/CBC/CTR/ECB, own pure-Rust
# AES). The X509 and PKey wrappers live next to this file.
require "digest"
require "jdruby/openssl_native.so"

module OpenSSL
  VERSION = "3.3.0"

  def self.secure_compare(a, b)
    hashed_a = OpenSSL::Digest.digest("SHA256", a)
    hashed_b = OpenSSL::Digest.digest("SHA256", b)
    OpenSSL.fixed_length_secure_compare(hashed_a, hashed_b) && a == b
  end

  class Digest
    def self.digest(name, data)
      super(data, name)
    end

    %w[MD5 SHA1 SHA224 SHA256 SHA384 SHA512 RIPEMD160].each do |name|
      klass = Class.new(self) {
        define_method(:initialize) { |data = nil| super(name, data) }
      }
      singleton = (class << klass; self; end)
      singleton.class_eval {
        define_method(:digest) { |data| new.digest(data) }
        define_method(:hexdigest) { |data| new.hexdigest(data) }
      }
      const_set(name, klass)
    end
    remove_const(:SHA224) # not provided by the RustCrypto subset

    def self.const_missing(name)
      raise NameError, "uninitialized constant OpenSSL::Digest::#{name}"
    end
  end

  def self.Digest(name)
    OpenSSL::Digest.const_get(name)
  end

  class HMAC
    def ==(other)
      return false unless HMAC === other
      return false unless digest.bytesize == other.digest.bytesize
      OpenSSL.fixed_length_secure_compare(digest, other.digest)
    end

    def base64digest
      [digest].pack("m0")
    end

    alias inspect hexdigest
    alias to_s hexdigest

    class << self
      def base64digest(digest, key, data)
        [digest(digest, key, data)].pack("m0")
      end
    end
  end

  # OpenSSL::Cipher for AES-{128,192,256}-{GCM,CBC,CTR,ECB} over the stateless AES
  # primitives of OpenSSL::JDCipher (openssl.rs, pure Rust). Stream modes (GCM, CTR)
  # return output from #update as it comes; GCM verifies the tag in #final.
  class Cipher
    class CipherError < OpenSSLError; end

    MODES = %w[gcm cbc ctr ecb].freeze
    def self.ciphers
      %w[128 192 256].product(MODES).map { |b, m| "aes-#{b}-#{m}" } + ["chacha20-poly1305"]
    end

    attr_reader :name, :key_len, :iv_len, :block_size

    # al3: AES names parsed once (Rails cookie encryption builds ~6 Ciphers
    # per request: each made a MatchData, $1/$2, the name parts, a Hash, an
    # Array and two IV Strings). JDRUBY_SSL_CIPHER_FAST=0: always parse.
    AES_SPEC = %w[128 192 256].product(MODES).to_h { |b, m|
      [-"aes-#{b}-#{m}", [b.to_i, -m, -(m == "gcm" ? "id-aes#{b}-GCM" : "AES-#{b}-#{m.upcase}"), { "gcm" => 12, "ecb" => 0 }.fetch(m, 16), %w[gcm ctr].include?(m) ? 1 : 16].freeze]
    }.freeze
    ZERO_IV = { 0 => "".b.freeze, 12 => ("\0" * 12).b.freeze, 16 => ("\0" * 16).b.freeze }.freeze
    FAST = ENV["JDRUBY_SSL_CIPHER_FAST"] != "0"
    private_constant :AES_SPEC, :ZERO_IV, :FAST

    def initialize(name)
      if FAST && (sp = AES_SPEC[name])
        @bits, @mode, nm, @iv_len, @block_size = sp
        @name = +nm
        @key_len = @bits / 8
        @padding = true
        @encrypt = true
        @key = nil
        @iv = +ZERO_IV[@iv_len]
        @auth_tag_len = 16
        reset
        return
      end
      n = name.to_s.downcase
      n = "aes-#{$1}-cbc" if n =~ /\Aaes-?(128|192|256)\z/
      if n == "chacha20-poly1305"
        @bits = 256
        @mode = "chacha"
        @name = "ChaCha20-Poly1305"
        @key_len = 32
        @iv_len = 12
        @block_size = 1
        @padding = true
        @encrypt = true
        @key = nil
        @iv = 0.chr.b * 12
        @auth_tag_len = 16
        reset
        return
      end
      unless n =~ /\Aaes-?(128|192|256)-(gcm|cbc|ctr|ecb)\z/
        raise RuntimeError, "unsupported cipher algorithm (#{name})"
      end
      @bits = $1.to_i
      @mode = $2
      @name = @mode == "gcm" ? "id-aes#{@bits}-GCM" : "AES-#{@bits}-#{@mode.upcase}"
      @key_len = @bits / 8
      @iv_len = { "gcm" => 12, "ecb" => 0 }.fetch(@mode, 16)
      @block_size = %w[gcm ctr].include?(@mode) ? 1 : 16
      @padding = true
      @encrypt = true
      @key = nil
      @iv = "\0".b * @iv_len
      @auth_tag_len = 16
      reset
    end

    def encrypt(*) = (@encrypt = true; reset; self)
    def decrypt(*) = (@encrypt = false; reset; self)
    def authenticated? = aead?
    def aead? = @mode == "gcm" || @mode == "chacha"
    def padding=(v)
      @padding = v != 0 && v != false
    end

    def key=(k)
      k = k.to_s.b
      raise ArgumentError, "key must be #{@key_len} bytes" unless k.bytesize == @key_len
      @key = k
      reset
    end

    def iv=(v)
      v = v.to_s.b
      if @mode == "gcm" ? v.empty? : v.bytesize != @iv_len
        raise ArgumentError, "iv must be #{@iv_len} bytes"
      end
      @iv = v
      reset
    end

    def iv_len=(n)
      raise CipherError, "iv_len= only for AEAD ciphers" unless aead?
      @iv_len = n
    end

    def key_len=(n)
      raise ArgumentError, "key_len= not supported" unless n == @key_len
    end

    def random_key = (self.key = OpenSSL::Random.random_bytes(@key_len))
    def random_iv = (self.iv = OpenSSL::Random.random_bytes(@iv_len))

    def auth_data=(d)
      raise CipherError, "AEAD not supported by this cipher" unless aead?
      @aad = d.to_s.b
    end

    def auth_tag=(t)
      raise CipherError, "authentication tag not supported by this cipher" unless aead?
      @tag_in = t.to_s.b
    end

    def auth_tag(len = 16)
      raise CipherError, "authentication tag not supported by this cipher" unless aead?
      raise CipherError, "retrieving the authentication tag failed" unless @tag
      @tag[0, len]
    end

    def reset
      @buf = "".b
      @off = 0
      @ct = "".b
      @aad = "".b
      @tag = nil
      @chain = nil
      @ctr0 = nil
      self
    end

    def update(data, buffer = nil)
      raise CipherError, "key not set" unless @key
      data = data.to_s.b
      raise ArgumentError, "data must not be empty" if data.empty?
      out = case @mode
            when "gcm", "ctr" then stream(data)
            when "chacha" then chacha(data)
            else blocks(data, final: false)
            end
      buffer ? buffer.replace(out) : out
    end

    def final
      raise CipherError, "key not set" unless @key
      case @mode
      when "gcm", "chacha"
        tag = @mode == "gcm" ? JDCipher.gcm_tag(@key, @iv, @aad, @ct) : JDPK.chacha_tag(@key, @iv, @aad, @ct)
        if @encrypt
          @tag = tag
        # jdruby: tags shorter than 96 bits are rejected (OpenSSL accepts down to 1 byte)
        elsif !@tag_in || @tag_in.bytesize < 12 || @tag_in.bytesize > 16 || !OpenSSL.fixed_length_secure_compare(tag[0, @tag_in.bytesize], @tag_in)
          raise CipherError, ""
        end
        "".b
      when "ctr" then "".b
      else blocks("".b, final: true)
      end
    end

    private

    def chacha(data)
      out = JDPK.chacha(@key, @iv, @off, data)
      @off += data.bytesize
      @ct << (@encrypt ? out : data)
      out
    end

    def stream(data)
      @ctr0 ||= @mode == "gcm" ? JDCipher.gcm_ctr1(@key, @iv) : @iv
      out = JDCipher.ctr(@key, @ctr0, @off, data, @mode == "gcm")
      @off += data.bytesize
      @ct << (@encrypt ? out : data) if @mode == "gcm"
      out
    end

    def blocks(data, final:)
      @buf << data
      if final
        if @encrypt
          if @padding
            n = 16 - @buf.bytesize % 16
            @buf << (n.chr * n)
          elsif @buf.bytesize % 16 != 0
            raise CipherError, "data not multiple of block length"
          end
          return run(@buf.slice!(0, @buf.bytesize))
        end
        raise CipherError, "wrong final block length" if @buf.bytesize % 16 != 0
        out = run(@buf.slice!(0, @buf.bytesize))
        return out unless @padding
        raise CipherError, "bad decrypt" if out.bytesize < 16
        # padding check without data-dependent early exits (padding-oracle hardening):
        # every one of the last 16 bytes is examined, masks instead of comparisons
        last = out.byteslice(-16, 16).bytes
        n = last[15]
        bad = (((n - 1) >> 8) & 1) | (((16 - n) >> 8) & 1)
        16.times { |i| bad |= (((15 - i - n) >> 8) & 1) * (last[i] ^ n) }
        n = 16 if n > 16
        raise CipherError, "bad decrypt" if bad != 0
        return out.byteslice(0, out.bytesize - n)
      end
      # keep one full block back when decrypting with padding: it may be the last one
      keep = @buf.bytesize % 16
      keep = 16 if keep == 0 && !@encrypt && @padding && @buf.bytesize > 0
      n = @buf.bytesize - keep
      n <= 0 ? "".b : run(@buf.slice!(0, n))
    end

    def run(chunk)
      return "".b if chunk.empty?
      if @mode == "ecb"
        JDCipher.ecb(@encrypt, @key, chunk)
      else
        @chain ||= @iv
        out = JDCipher.cbc(@encrypt, @key, @chain, chunk)
        @chain = (@encrypt ? out : chunk).byteslice(-16, 16)
        out
      end
    end
  end
end

require_relative "openssl/asn1"
require_relative "openssl/pkey"
require_relative "openssl/x509"

module OpenSSL
  module KDF
    def self.scrypt(pass, **kw)
      missing = %i[salt N r p length].reject { |k| kw.key?(k) }
      unless missing.empty?
        raise ArgumentError, "missing keyword#{missing.size > 1 ? 's' : ''}: #{missing.map(&:inspect).join(', ')}"
      end
      unknown = kw.keys - %i[salt N r p length]
      raise ArgumentError, "unknown keyword#{unknown.size > 1 ? 's' : ''}: #{unknown.map(&:inspect).join(', ')}" unless unknown.empty?
      int = ->(x) do
        next x if x.is_a?(::Integer)
        raise TypeError, "no implicit conversion of #{x.nil? ? 'nil' : x.class} into Integer" unless x.respond_to?(:to_int)
        x.to_int
      end
      n, r, p, len = int.(kw[:N]), int.(kw[:r]), int.(kw[:p]), int.(kw[:length])
      raise ArgumentError, "negative string size (or size too big)" if len < 0
      if n < 2 || n & (n - 1) != 0 || r < 1 || p < 1 || r * p >= 1 << 30 || n >= 1 << (16 * r) || 128 * r * n > 1 << 30
        raise KDFError, "EVP_PBE_scrypt: invalid parameters"
      end
      return "".b if len.zero?
      JDPK.scrypt(pass, kw[:salt], n, r, p, len)
    end

    def self.hkdf(ikm, salt:, info:, length:, hash:)
      prk = OpenSSL::HMAC.digest(hash, salt.to_s, ikm.to_s)
      out = "".b
      t = "".b
      i = 1
      while out.bytesize < length
        t = OpenSSL::HMAC.digest(hash, prk, t + info.to_s.b + i.chr)
        out << t
        i += 1
      end
      out.byteslice(0, length)
    end
  end

# ---- SSL (rustls via JDTLS; crates/jdruby-core/src/tls.rs) ----
  module SSL
    class SSLError < OpenSSLError; end
    class SSLErrorWaitReadable < SSLError
      include IO::WaitReadable
    end
    class SSLErrorWaitWritable < SSLError
      include IO::WaitWritable
    end
    VERIFY_NONE = 0
    VERIFY_PEER = 1
    VERIFY_FAIL_IF_NO_PEER_CERT = 2
    VERIFY_CLIENT_ONCE = 4
    OP_ALL = 0x80000BFF
    OP_NO_SSLv2 = 0
    OP_NO_SSLv3 = 0x02000000
    OP_NO_COMPRESSION = 0x00020000
    TLS1_VERSION = 0x301
    TLS1_1_VERSION = 0x302
    TLS1_2_VERSION = 0x303
    TLS1_3_VERSION = 0x304

    class Session
      attr_reader :time, :timeout
      def initialize(*) = (@time = Time.now; @timeout = 0)
    end

    class SSLContext
      SESSION_CACHE_OFF = 0
      SESSION_CACHE_CLIENT = 1
      SESSION_CACHE_SERVER = 2
      SESSION_CACHE_BOTH = 3
      SESSION_CACHE_NO_INTERNAL_STORE = 0x300
      DEFAULT_PARAMS = { verify_mode: VERIFY_PEER, verify_hostname: true }.freeze
      DEFAULT_CERT_STORE = OpenSSL::X509::Store.new

      attr_accessor :verify_mode, :verify_hostname, :cert_store, :ca_file, :ca_path, :cert, :key,
                    :extra_chain_cert, :timeout, :verify_depth, :verify_callback, :ssl_version, :ciphers,
                    :min_version, :max_version, :options, :session_cache_mode, :session_new_cb,
                    :session_remove_cb, :alpn_protocols, :servername_cb, :ssl_timeout, :ecdh_curves
      def initialize(version = nil)
        @verify_mode = VERIFY_NONE
        @verify_hostname = false
        @session_cache_mode = SESSION_CACHE_CLIENT
        @options = OP_ALL
      end

      def set_params(params = {})
        DEFAULT_PARAMS.merge(params).each { |k, v| public_send("#{k}=", v) if respond_to?("#{k}=") }
        @cert_store ||= DEFAULT_CERT_STORE
        params
      end

      def setup = (@setup = true)
      def freeze = (setup; super)

      def add_certificate(cert, key, extra = nil)
        @cert = cert
        @key = key
        @extra_chain_cert = extra
        self
      end

      def ssl_version=(_)
        nil
      end
      def set_minmax_proto_version(*) = nil
      def session_add(*) = true
      def session_remove(*) = true
      def flush_sessions(*) = self
      def tmp_dh=(_)
        nil
      end
      def tmp_dh_callback=(_)
        nil
      end
      def security_level = 1
      def security_level=(_)
        nil
      end
      def keylog_cb=(_)
        nil
      end
      def alpn_select_cb=(cb)
        (@alpn_select_cb = cb)
      end
      def npn_protocols=(_)
        nil
      end

      # [lowest, highest] allowed protocol version (0x303 / 0x304 ...) from min_version /
      # max_version (Integer or :TLS1_2-style Symbol); nil bound = unlimited
      def __proto_range
        conv = lambda do |v|
          case v
          when nil then nil
          when Integer then v
          else OpenSSL::SSL.const_get(:"#{v.to_s.sub(/\ATLSv/, "TLS")}_VERSION")
          end
        end
        [conv.(@min_version) || 0, conv.(@max_version) || 0xffff]
      end

      # client certificate: like OpenSSL's auto chain, with no extra_chain_cert the issuers
      # found in ca_file / ca_path / cert_store are sent after the certificate, up to the
      # self-signed root (puma test_verify_fail_if_client_unknown_ca expects the server to
      # see "self-signed certificate in certificate chain")
      def __client_credentials
        chain, key = __server_credentials
        return [chain, key] unless Array(@extra_chain_cert).empty?
        pool = []
        pool.concat(OpenSSL::X509::Certificate.load_file(@ca_file)) if @ca_file && File.file?(@ca_file) rescue nil
        Dir.glob(File.join(@ca_path, "*")).each { |f| pool.concat(OpenSSL::X509::Certificate.load_file(f)) rescue nil } if @ca_path
        pool.concat(@cert_store.added_certs) if @cert_store.respond_to?(:added_certs) && !@cert_store.equal?(DEFAULT_CERT_STORE)
        cur = @cert
        seen = [cur.to_der]
        while (iss = pool.find { |c| c.subject.to_der == cur.issuer.to_der && !seen.include?(c.to_der) })
          chain << iss.to_der
          seen << iss.to_der
          break if iss.subject.to_der == iss.issuer.to_der
          cur = iss
        end
        [chain, key]
      end

      # [chain DERs, PKCS#8 key DER]
      def __server_credentials
        raise SSLError, "SSL_CTX_use_certificate: no certificate" unless @cert
        chain = [@cert, *Array(@extra_chain_cert)].map(&:to_der)
        [chain, @key&.private_to_der]
      end

      # trust anchors for a verifying client: nil = the built-in Mozilla roots
      # Explicit configuration (ca_file / ca_path / a custom store) trusts exactly what it
      # names - an empty or unreadable set trusts nothing, never the built-in roots. A
      # custom store that called set_default_paths also trusts the system bundle.
      def __roots
        extra = []
        explicit = false
        if @ca_file
          explicit = true
          got = begin
            OpenSSL::X509::Certificate.load_file(@ca_file)
          rescue OpenSSL::X509::CertificateError, SystemCallError
            []
          end
          raise SSLError, "SSL_CTX_load_verify_file: no certificate or crl found" if got.empty?
          extra.concat(got)
        end
        if @ca_path
          explicit = true
          Dir.glob(File.join(@ca_path, "*")).each { |f| extra.concat(OpenSSL::X509::Certificate.load_file(f)) rescue nil }
        end
        st = @cert_store
        if st && !st.equal?(DEFAULT_CERT_STORE)
          if st.default_paths?
            own = st.certs
            return nil if own.empty? && !explicit
            extra.concat(own)
          else
            extra.concat(st.added_certs)
          end
          explicit = true
        end
        explicit ? extra.map(&:to_der) : nil
      end
    end

    # RFC 6125 host matching (CRuby's algorithm, two deliberate tightenings: a wildcard
    # must be the whole left-most label - no "f*.example.com" - and the subject CN is
    # never consulted once a subjectAltName extension exists). IP hosts match IP SANs
    # by address, or a DNS SAN / CN only literally (never a wildcard).
    def self.verify_certificate_identity(cert, hostname)
      hostname = hostname.to_s
      ip = __ip(hostname)
      san = cert.extensions.find { |e| e.oid == "subjectAltName" }
      if san
        return san.value.split(/,\s*/).any? do |g|
          k, v = g.split(":", 2)
          case k
          when "DNS" then ip ? v == hostname : verify_hostname(hostname, v)
          when "IP Address" then !ip.nil? && __ip(v) == ip
          else false
          end
        end
      end
      cn = cert.subject.to_a.find { |n, _| n == "CN" }
      return false unless cn
      ip ? cn[1] == hostname : verify_hostname(hostname, cn[1])
    end

    def self.__ip(s)
      return nil unless s.match?(/\A[\d.]+\z/) || s.include?(":")
      require "ipaddr"
      IPAddr.new(s.delete("[]"))
    rescue ArgumentError
      nil
    end

    def self.verify_hostname(hostname, san)
      return false if san.nil? || san.empty?
      return false unless san.ascii_only? && hostname.ascii_only?
      san_parts = san.downcase.split(".")
      return san == hostname if san_parts.size < 2
      host_parts = hostname.downcase.split(".")
      return false unless san_parts.size == host_parts.size
      return false unless verify_wildcard(host_parts.shift, san_parts.shift)
      san_parts == host_parts
    end

    def self.verify_wildcard(domain_component, san_component)
      return san_component == domain_component unless san_component.include?("*")
      san_component == "*" && !domain_component.to_s.empty?
    end

    class SSLServer
      attr_accessor :start_immediately

      def initialize(svr, ctx)
        @svr = svr
        @ctx = ctx
        @start_immediately = true
      end

      def to_io = @svr
      def listen(backlog = 5) = @svr.listen(backlog)
      def shutdown(how = Socket::SHUT_RDWR) = @svr.shutdown(how)
      def close = @svr.close
      def closed? = @svr.closed?
      def addr = @svr.addr
      def local_address = @svr.local_address
      def fileno = @svr.fileno

      def accept
        sock = @svr.accept
        begin
          ssl = SSLSocket.new(sock, @ctx)
          ssl.sync_close = true
          ssl.accept if @start_immediately
          ssl
        rescue Exception
          sock.close
          raise
        end
      end
    end

    class SSLSocket
      attr_reader :io, :context, :hostname
      attr_accessor :sync_close, :session, :sync
      alias to_io io

      def initialize(io, ctx = SSLContext.new)
        @io = io
        @context = ctx
        @sync_close = false
        @sync = true
        @handle = nil
        @closed = false
        @rbuf = +"".b
      end

      def hostname=(h)
        @hostname = h
      end

      def __handle
        @handle ||= if @server
                      chain, key = @context.__server_credentials
                      JDTLS.server(@io, chain, key, @context.alpn_protocols, @context.__proto_range)
                    else
                      verify = @context.verify_mode.to_i & VERIFY_PEER != 0
                      JDTLS.new(@io, @hostname || (@io.remote_address.ip_address rescue nil), verify,
                                verify ? @context.__roots : nil, @context.alpn_protocols,
                                @context.verify_hostname ? true : false, @context.__proto_range,
                                @context.cert && @context.key ? @context.__client_credentials : nil)
                    end
      end
      private :__handle

      def connect
        JDTLS.handshake(__handle, false)
        self
      end

      def accept
        @server = true
        JDTLS.handshake(__handle, false)
        self
      end

      def connect_nonblock(exception: true)
        r = JDTLS.handshake(__handle, true)
        return self if r == true
        return r unless exception
        raise SSLErrorWaitWritable, "write would block" if r == :wait_writable
        raise SSLErrorWaitReadable, "read would block"
      end

      def accept_nonblock(exception: true)
        @server = true
        connect_nonblock(exception: exception)
      end

      def post_connection_check(host)
        c = peer_cert
        unless c && OpenSSL::SSL.verify_certificate_identity(c, host)
          raise SSLError, "hostname \"#{host}\" does not match the server certificate"
        end
        true
      end

      def peer_cert_chain
        d = @handle && JDTLS.peer_certs(@handle)
        d&.map { |x| OpenSSL::X509::Certificate.new(x) }
      end

      def peer_cert = peer_cert_chain&.first
      def verify_result = OpenSSL::X509::V_OK
      def ssl_version = JDTLS.info(__handle)[0]
      # rustls suite names -> OpenSSL names and key bits, as CRuby's SSLSocket#cipher
      # ([name, version, bits, alg_bits]; puma test_ssl_ciphersuites)
      CIPHER_NAMES = {
        "TLS13_AES_128_GCM_SHA256" => ["TLS_AES_128_GCM_SHA256", 128],
        "TLS13_AES_256_GCM_SHA384" => ["TLS_AES_256_GCM_SHA384", 256],
        "TLS13_CHACHA20_POLY1305_SHA256" => ["TLS_CHACHA20_POLY1305_SHA256", 256],
        "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256" => ["ECDHE-ECDSA-AES128-GCM-SHA256", 128],
        "TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384" => ["ECDHE-ECDSA-AES256-GCM-SHA384", 256],
        "TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256" => ["ECDHE-ECDSA-CHACHA20-POLY1305", 256],
        "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256" => ["ECDHE-RSA-AES128-GCM-SHA256", 128],
        "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384" => ["ECDHE-RSA-AES256-GCM-SHA384", 256],
        "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256" => ["ECDHE-RSA-CHACHA20-POLY1305", 256],
      }.freeze
      def cipher
        raw = JDTLS.info(__handle)[1]
        name, bits = CIPHER_NAMES.fetch(raw) { [raw, 0] }
        [name, ssl_version, bits, bits]
      end
      def state = "SSLOK "
      def alpn_protocol = @handle && JDTLS.info(@handle)[2]
      def session_reused? = false
      def client_ca = nil
      def finished_message = nil
      def peer_finished_message = nil
      def tmp_key = nil
      def closed? = @closed

      # data already pulled in by #gets is served first
      def sysread(len, buf = nil)
        len = len.to_i
        return (buf ? buf.replace("".b) : "".b) if len.zero?
        d = @rbuf.empty? ? JDTLS.read(__handle, len, false) : @rbuf.slice!(0, len)
        raise EOFError, "end of file reached" if d.nil?
        buf ? buf.replace(d) : d
      end

      def readpartial(len, buf = nil)
        sysread(len, buf)
      end

      def read_nonblock(len, buf = nil, exception: true)
        return (buf ? buf.replace(@rbuf.slice!(0, len)) : @rbuf.slice!(0, len)) unless @rbuf.empty? || len.zero?
        return (buf ? buf.replace("".b) : "".b) if len.zero?
        d = JDTLS.read(__handle, len, true)
        if d == :wait_writable
          return d unless exception
          raise SSLErrorWaitWritable, "write would block"
        end
        if d == :wait_readable
          return :wait_readable unless exception
          raise SSLErrorWaitReadable, "read would block"
        end
        if d.nil?
          return nil unless exception
          raise EOFError, "end of file reached"
        end
        buf ? buf.replace(d) : d
      end

      def syswrite(s) = JDTLS.write(__handle, s.to_s.b)
      def write(*s) = s.sum { |x| syswrite(x) }
      def write_nonblock(s, exception: true)
        r = JDTLS.write(__handle, s.to_s.b, true)
        return r unless r == :wait_writable
        return r unless exception
        raise SSLErrorWaitWritable, "write would block"
      end
      def <<(s) = (write(s); self)
      def print(*a) = (write(*a.map(&:to_s)); nil)
      def puts(*a)
        write(*(a.empty? ? ["\n"] : a.map { |x| x = x.to_s; x.end_with?("\n") ? x : x + "\n" }))
        nil
      end
      def flush = self

      def gets(sep = $/)
        loop do
          if (i = @rbuf.index(sep))
            return @rbuf.slice!(0, i + sep.bytesize)
          end
          d = JDTLS.read(__handle, 16384, false)
          if d.nil?
            return nil if @rbuf.empty?
            return @rbuf.slice!(0..)
          end
          @rbuf << d
        end
      end

      def read(len = nil, buf = nil)
        out = @rbuf.slice!(0..)
        while len.nil? || out.bytesize < len
          d = JDTLS.read(__handle, len ? len - out.bytesize : 16384, false)
          break if d.nil?
          out << d
        end
        return nil if len && len > 0 && out.empty?
        buf ? buf.replace(out) : out
      end

      def sysclose
        return if @closed
        @closed = true
        begin
          JDTLS.close(@handle) if @handle
        ensure
          @io.close if @sync_close && !@io.closed? && (!@handle || JDTLS.attached?(@handle, @io))
        end
        nil
      end
      alias close sysclose

      def close_write = nil
      def wait_readable(t = nil) = @io.wait_readable(t)
      def wait_writable(t = nil) = @io.wait_writable(t)
      def fileno = @io.fileno
      def setsockopt(*a) = @io.setsockopt(*a)
      def local_address = @io.local_address
      def remote_address = @io.remote_address
    end
  end
end
