# Test stub: the box Ruby builds lack OpenSSL; bcrypt only needs random bytes.
require "securerandom"
module OpenSSL
  module Random
    def self.random_bytes(n) = SecureRandom.random_bytes(n)
  end
end
