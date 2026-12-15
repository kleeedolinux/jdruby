class Animal
  attr_reader :name
  attr_accessor :age
  @@count = 0
  KINGDOM = "animalia"
  def initialize(name, age = 1)
    @name = name
    @age = age
    @@count += 1
  end
  def self.count = @@count
  def speak = "..."
  def to_s = "#{self.class.name.downcase} #{@name}"
  def inspect = "#<#{self.class} #{@name}>"
  def <=>(o) = age <=> o.age
  include Comparable
  protected def secret = 42
  private
  def hidden = 1
  public
  def cmp_secret(o) = o.secret
end
class Dog < Animal
  def initialize(name)
    super(name, 3)
    @tricks = []
  end
  def speak = "Woof (#{super})"
  def learn(t) = (@tricks << t; self)
  def tricks = @tricks.dup
end
d = Dog.new("Rex")
a = Animal.new("Generic")
puts d, a
p d, d.speak, d.age, d.name, Animal.count, Dog.superclass, Dog.ancestors.take(3)
d.age = 5
p d > a, [d, a].min, d.between?(a, d), d.learn(:sit).learn(:roll).tricks
p d.is_a?(Animal), d.kind_of?(Dog), a.is_a?(Dog), Dog === d, d.instance_of?(Animal), Dog < Animal, Animal <= Animal
p d.respond_to?(:speak), d.respond_to?(:hidden), d.respond_to?(:secret), a.cmp_secret(d)
begin; d.hidden; rescue NoMethodError => e; puts e.message; end
begin; d.secret; rescue NoMethodError => e; puts e.message; end
p d.instance_variables, d.instance_variable_get(:@name), Animal::KINGDOM, Dog::KINGDOM
p Animal.instance_methods(false).sort, Dog.instance_method(:speak).owner, d.method(:name).owner
p d.frozen?, d.dup.name, d.class.name, Dog.name, Class.new.name, d.public_methods(false).sort
class Animal
  def extra = :reopened
end
p d.extra
o = Object.new
def o.single = :ton
p o.single, o.singleton_methods
p defined?(d.name), defined?(d.nope), defined?(Animal), defined?(Nope), defined?(@x), defined?(puts), defined?(String.new)
