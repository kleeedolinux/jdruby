# A user callback can return an ephemeral object. A later read must call
# the callback again even if the constant serial did not change.
module C13Fallback
  def self.const_missing(name)
    @count = (@count || 0) + 1
    [name, @count]
  end
  def self.lookup
    Missing
  end
end
p 5.times.map { GC.start; C13Fallback.lookup }
p 300.times.all? { |i| C13Fallback.lookup == [:Missing, i + 6] }

module C13Secret
  X = :hidden
  private_constant :X
  def self.const_missing(name)
    $secret_calls = ($secret_calls || 0) + 1
    X
  end
end
p 6.times.map { C13Secret::X }
p $secret_calls

# Reuse one method body with different constant tables, then update a
# constant, including after an intervening full collection.
def define_reader(object)
  class << object
    def read_x = X
  end
end
a, b = Object.new, Object.new
a.singleton_class.const_set(:X, [:a])
b.singleton_class.const_set(:X, [:b])
define_reader(a)
define_reader(b)
p 300.times.all? { [a.read_x, b.read_x] == [[:a], [:b]] }
GC.start
b.singleton_class.send(:remove_const, :X)
b.singleton_class.const_set(:X, :new)
p a.read_x, b.read_x

Warning[:deprecated] = true
$deprecated = []
def Warning.warn(message, category: nil)
  $deprecated << message[/constant .* is deprecated/] if message.include?("is deprecated")
end
class C13Origin
  OLD = :old
  deprecate_constant :OLD
  def self.direct = OLD
end
class C13Child < C13Origin
  def self.inherited_read = OLD
end
p C13Origin.direct, C13Child.inherited_read
2.times { C13Child.const_get(:OLD) }
p $deprecated
copy = C13Origin.dup
p copy.const_source_location(:OLD) == C13Origin.const_source_location(:OLD)
$deprecated.clear
copy.const_get(:OLD)
p $deprecated.size
copy.private_constant(:OLD)
copy.send(:remove_const, :OLD)
copy.const_set(:OLD, 42)
$deprecated.clear
p copy::OLD, $deprecated.size
copy.freeze
[:private_constant, :deprecate_constant, :remove_const].each do |name|
  begin
    copy.send(name, :OLD)
  rescue => e
    p e.class
  end
end
