# REFERENCE-ONLY shim (tools/gemtest.sh puts this dir on the reference's -I path).
# The reference build on the box has no openssl extension (no libssl headers). Gems such
# as bcrypt, rack-session and activesupport require "openssl" at load time; this pure-Ruby
# subset (Digest, HMAC, PKCS5 pbkdf2, Random, secure compare) lets them load and covers
# the deterministic operations smoke scripts use. No Cipher, no PKey, no SSL sockets.
require "digest"
require "securerandom"

module OpenSSL
  VERSION = "4.0.0"
  OPENSSL_VERSION = "refshim"
  OPENSSL_LIBRARY_VERSION = "refshim"
  OPENSSL_VERSION_NUMBER = 0x30000000
  class OpenSSLError < StandardError; end

  def self.fixed_length_secure_compare(a, b)
    raise ArgumentError, "inputs must be of equal length" unless a.bytesize == b.bytesize
    r = 0
    a.bytes.zip(b.bytes) { |x, y| r |= x ^ y }
    r == 0
  end

  def self.secure_compare(a, b)
    ha = ::Digest::SHA256.digest(a)
    hb = ::Digest::SHA256.digest(b)
    fixed_length_secure_compare(ha, hb) && a == b
  end

  class Digest
    ALG = { "MD5" => ::Digest::MD5, "SHA1" => ::Digest::SHA1, "SHA256" => ::Digest::SHA256,
            "SHA384" => ::Digest::SHA384, "SHA512" => ::Digest::SHA512 }
    BLOCK = { "MD5" => 64, "SHA1" => 64, "SHA256" => 64, "SHA384" => 128, "SHA512" => 128 }
    attr_reader :name

    def initialize(name = self.class.name.split("::").last, data = nil)
      @name = name.to_s.upcase.delete("-")
      @d = ALG.fetch(@name) { raise RuntimeError, "Unsupported digest algorithm (#{name})" }.new
      @d << data if data
    end

    def update(s) = (@d << s; self)
    alias << update
    def digest(s = nil) = s ? self.class.new(@name, s).digest : @d.digest
    def hexdigest(s = nil) = digest(s).unpack1("H*")
    def digest_length = @d.digest_length
    def block_length = BLOCK[@name]
    def reset = (@d.reset; self)
    def self.digest(name, s) = new(name, s).digest
    def self.hexdigest(name, s) = new(name, s).hexdigest

    ALG.each_key do |n|
      const_set(n, Class.new(self) do
        define_method(:initialize) { |data = nil| super(n, data) }
        define_singleton_method(:digest) { |s| new(s).digest }
        define_singleton_method(:hexdigest) { |s| new(s).hexdigest }
      end)
    end
  end

  class HMAC
    def self.digest(dig, key, data) = new(key, dig).update(data).digest
    def self.hexdigest(dig, key, data) = new(key, dig).update(data).hexdigest
    def self.base64digest(dig, key, data) = [digest(dig, key, data)].pack("m0")

    def initialize(key, dig)
      @dn = dig.is_a?(String) ? dig : dig.name
      bl = Digest.new(@dn).block_length
      key = Digest.digest(@dn, key) if key.bytesize > bl
      key = key.b.ljust(bl, "\0")
      @ok = key.bytes.map { _1 ^ 0x5c }.pack("C*")
      @inner = Digest.new(@dn)
      @inner << key.bytes.map { _1 ^ 0x36 }.pack("C*")
    end

    def update(s) = (@inner << s; self)
    alias << update
    def digest = Digest.digest(@dn, @ok + @inner.digest)
    def hexdigest = digest.unpack1("H*")
  end

  module PKCS5
    def self.pbkdf2_hmac(pass, salt, iter, len, dig)
      dn = dig.is_a?(String) ? dig : dig.name
      out = "".b
      i = 1
      while out.bytesize < len
        u = HMAC.digest(dn, pass, salt + [i].pack("N"))
        t = u.bytes
        (iter - 1).times do
          u = HMAC.digest(dn, pass, u)
          ub = u.bytes
          t.each_index { |k| t[k] ^= ub[k] }
        end
        out << t.pack("C*")
        i += 1
      end
      out[0, len]
    end

    def self.pbkdf2_hmac_sha1(pass, salt, iter, len) = pbkdf2_hmac(pass, salt, iter, len, "SHA1")
  end

  module KDF
    def self.pbkdf2_hmac(pass, salt:, iterations:, length:, hash:) = PKCS5.pbkdf2_hmac(pass, salt, iterations, length, hash)
  end

  module Random
    def self.random_bytes(n) = ::Random.urandom(n)
  end

  module SSL
    VERIFY_NONE = 0
    VERIFY_PEER = 1
    class SSLError < OpenSSLError; end
  end

  module X509
    class Certificate; end
    class Store; def set_default_paths; end; end
    DEFAULT_CERT_FILE = "/etc/ssl/certs/ca-certificates.crt"
    DEFAULT_CERT_DIR = "/etc/ssl/certs"
  end
end
