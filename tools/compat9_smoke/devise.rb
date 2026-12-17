# compat9 gem smoke: Devise loads on Rails, its bcrypt password digest and token helpers
require "rails"
require "action_controller/railtie"
require "devise"
require "devise/version"
p Devise::VERSION.split(".").size, Devise.stretches
Devise.stretches = 4
d = Devise::Encryptor.digest(Class.new { def self.stretches = 4; def self.pepper = nil }, "secret")
p d.start_with?("$2a$04$"), d.size
k = Class.new { def self.stretches = 4; def self.pepper = nil }
p Devise::Encryptor.compare(k, d, "secret"), Devise::Encryptor.compare(k, d, "nope")
p Devise.friendly_token(20).size, Devise.secure_compare("a", "a"), Devise.secure_compare("a", "b")
p Devise.mappings, Devise::Models.instance_methods.size >= 0
