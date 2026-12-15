# faker with a fixed seed: deterministic across implementations only if Random matches CRuby's MT
require "faker"
Faker::Config.random = Random.new(42)
p Faker::Name.name, Faker::Internet.email, Faker::Address.city
p Faker::Number.between(from: 1, to: 100), Faker::Lorem.words(number: 3)
Faker::Config.locale = :de
p Faker::Address.country
