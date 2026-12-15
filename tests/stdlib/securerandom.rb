require "securerandom"
p SecureRandom.hex(8).size, SecureRandom.hex =~ /\A\h{32}\z/
p SecureRandom.uuid =~ /\A\h{8}-\h{4}-4\h{3}-[89ab]\h{3}-\h{12}\z/
p SecureRandom.random_bytes(10).bytesize, SecureRandom.random_bytes.encoding
r = SecureRandom.random_number(10)
p r.is_a?(Integer) && r >= 0 && r < 10
f = SecureRandom.random_number
p f.is_a?(Float) && f >= 0 && f < 1
p SecureRandom.alphanumeric(12) =~ /\A[A-Za-z0-9]{12}\z/
p SecureRandom.base64(9).size, SecureRandom.urlsafe_base64(9) =~ /\A[A-Za-z0-9_-]+\z/
p SecureRandom.uuid_v7.size

# SecureRandom / Random.urandom must not follow the seeded Mersenne Twister
srand(42); a = [SecureRandom.hex(16), Random.urandom(16)]
srand(42); b = [SecureRandom.hex(16), Random.urandom(16)]
p a[0] != b[0], a[1] != b[1], Random.urandom(0)

# Random::Formatter is mixed into Random (class and instances), as random.c does
require "random/formatter"
p Random.hex(4).size, Random.new(1).hex(4), Random.new(2).alphanumeric(6).size, Random.ancestors.include?(Random::Formatter)
s = Random.hex(2); s << "x"; p s.size
