# devise: load with an ActiveRecord model (sqlite3 memory) + password hashing
require "rails"
require "active_record/railtie"
require "action_controller/railtie"
require "devise"
require "devise/orm/active_record"
require "logger"
ENV["DATABASE_URL"] = "sqlite3::memory:"
class DApp < Rails::Application
  config.eager_load = false
  config.logger = Logger.new(nil)
  config.secret_key_base = "s" * 64
end
Devise.setup { |c| c.mailer_sender = "a@b.c"; c.stretches = 1 }
DApp.initialize!
ActiveRecord::Base.establish_connection(adapter: "sqlite3", database: ":memory:")
ActiveRecord::Migration.verbose = false
ActiveRecord::Schema.define do
  create_table(:users) { |t| t.string :email, null: false, default: ""; t.string :encrypted_password, null: false, default: "" }
end
class User < ActiveRecord::Base
  devise :database_authenticatable, :validatable
end
u = User.create!(email: "x@y.z", password: "secret123")
p u.valid_password?("secret123"), u.valid_password?("no"), User.new(email: "bad").valid?
