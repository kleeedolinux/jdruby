require "bcrypt"

salt = "$2a$04$abcdefghijklmnopqrstuu"
h = BCrypt::Engine.hash_secret("secret", salt)
p h
p BCrypt::Engine.hash_secret("other", salt) == h
pw = BCrypt::Password.new(h)
p pw == "secret", pw == "wrong", pw.cost, pw.salt, pw.version
p BCrypt::Engine.valid_salt?(salt), BCrypt::Engine.valid_salt?("nope")
g = BCrypt::Password.create("pass", cost: 4)
p g.cost, g == "pass", g.to_s.size
s = BCrypt::Engine.generate_salt(5)
p s.size, s.start_with?("$2a$05$")
