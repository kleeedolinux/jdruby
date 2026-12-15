# factory_bot with plain Ruby objects: sequences, traits, associations, attributes_for, build_list
require "factory_bot"
class User
  attr_accessor :name, :email, :admin, :posts
  def save! = (@saved = true)
end
class Post
  attr_accessor :title, :user
  def save! = true
end
FactoryBot.define do
  sequence(:email) { |n| "u#{n}@x.com" }
  factory :user do
    name { "Ann" }
    email { generate(:email) }
    admin { false }
    trait(:admin) { admin { true } }
  end
  factory :post do
    title { "T" }
    association :user, strategy: :build
  end
end
u = FactoryBot.build(:user, :admin, name: "Bob")
p [u.name, u.email, u.admin]
p FactoryBot.attributes_for(:user)
p FactoryBot.build_list(:user, 2).map(&:email)
pt = FactoryBot.build(:post)
p [pt.title, pt.user.class, pt.user.name]
p FactoryBot.create(:user).instance_variable_get(:@saved)
