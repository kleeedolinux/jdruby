module Named
  def name_of = @name
  def tag = @tag
end
classes = 6.times.map do |k|
  Class.new do
    include Named
    define_method(:initialize) do |n|
      k.times { |j| instance_variable_set("@pad#{j}", j) }
      @name = n
      @tag = k if k.even?
    end
  end
end
objs = 300.times.map { |i| classes[i % 6].new("o#{i}") }
r = []
20.times { objs.each { |o| r << o.name_of << o.tag } }
p r.size, r.compact.size, r.last(12)
o = classes[0].new("x")
p o.name_of
o.instance_variable_set(:@name, 5)
p o.name_of, o.tag
o.freeze
p o.name_of
