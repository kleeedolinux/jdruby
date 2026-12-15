require "bcrypt"
h = BCrypt::Password.create("secret", cost: 4)
p h.cost, h == "secret", h == "nope", h.to_s.size
p BCrypt::Engine.hash_secret("pw", "$2a$04$abcdefghijklmnopqrstuu")
