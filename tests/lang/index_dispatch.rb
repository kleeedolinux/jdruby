# A polymorphic [] / []= site, including Hash subclasses, deoptimisation,
# exceptions, and a writer whose return value is not the assigned value.
class Slots
  def [](key)
    @value
  end

  def []=(key, value)
    @value = value
    :written
  end
end

class SlotsHash < Hash
  def [](key)
    super(key) + 1
  end

  def []=(key, value)
    super(key, value + 1)
    :written
  end
end

def read_slot(obj, key)
  obj[key]
end

def write_slot(obj, key, value)
  obj[key] = value
end

a, b = Slots.new, SlotsHash.new
sum = 0
20_000.times do |i|
  x = i.even? ? a : b
  sum += write_slot(x, :x, i) + read_slot(x, :x)
end
p sum, a[:x], b[:x]

# Core containers retain their dedicated paths at the same hot sites.
h = Hash.new { |_, k| k }
ary = [1, 2]
p read_slot(h, :missing), write_slot(h, :x, 1.5), read_slot(h, :x)
p write_slot(ary, 4, 7), read_slot(ary, -1), read_slot(ary, 2), ary
p read_slot(5, 1)

def a.[](key)
  [:singleton, key]
end
p read_slot(a, :x), read_slot(b, :x)
class SlotsHash
  def [](key)
    raise ArgumentError, key.to_s
  end
  private :[]=
end
begin
  read_slot(b, :changed)
rescue ArgumentError => e
  p e.message
end
begin
  write_slot(b, :x, 9)
rescue NoMethodError => e
  p e.name
end

class Slots
  undef_method :[]
  def method_missing(name, *args)
    [name, args]
  end
end
p read_slot(Slots.new, :x), read_slot(a, :x)
