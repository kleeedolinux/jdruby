# sinatra/rack-protection base.rb:51: a class method defines an instance method with
# define_method whose block calls super(); the super must resolve against the method being
# defined (default_options), not the enclosing singleton method. Reference: {a: 1, b: 2}
class Base
  def default_options = { a: 1 }
  def self.default_options(options)
    define_method(:default_options) { super().merge(options) }
  end
end
class Sub < Base
  default_options b: 2
end
p Sub.new.default_options
