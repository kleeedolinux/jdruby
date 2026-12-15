require "active_model"
class Person
  include ActiveModel::Model
  attr_accessor :name, :age
  validates :name, presence: true
  validates :age, numericality: { greater_than: 0 }
end
p Person.new(name: "a", age: 3).valid?
q = Person.new(age: -1); p q.valid?, q.errors.full_messages
