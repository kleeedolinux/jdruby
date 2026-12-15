require "dry-struct"
require "dry-validation"
module Types
  include Dry.Types()
end
class User < Dry::Struct
  attribute :name, Types::Strict::String
  attribute :age, Types::Coercible::Integer
  attribute? :tags, Types::Array.of(Types::String).default([].freeze)
end
u = User.new(name: "a", age: "42")
p [u.name, u.age, u.tags, u.to_h]
begin
  User.new(name: 1, age: 2)
rescue Dry::Struct::Error => e
  puts e.message
end
class C < Dry::Validation::Contract
  params do
    required(:email).filled(:string)
    required(:age).value(:integer)
    optional(:nick).maybe(:string)
  end
  rule(:age) { key.failure("must be adult") if value < 18 }
end
r = C.new.call("email" => "x@y", "age" => "12")
p r.success?, r.errors.to_h, r.to_h
r = C.new.call("email" => "", "age" => "abc")
p r.errors.to_h
p C.new.call(email: "e", age: 30).success?
