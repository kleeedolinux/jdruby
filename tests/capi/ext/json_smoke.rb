require "json"

p JSON::Parser, JSON::Ext::Parser rescue p $!
p JSON.generator rescue p $!
doc = '{"a": [1, 2.5, -3e2, true, false, null, "xé\\n\\u2603"], "b": {"c": {}}, "d": []}'
obj = JSON.parse(doc)
p obj
p JSON.parse(doc, symbolize_names: true)
p JSON.generate(obj)
puts JSON.pretty_generate(obj)
p({ "k" => [1, nil, "s", 1.5, { "z" => true }] }.to_json)
p [1, "two", :three, 4.0, nil, true].to_json
p "quote\"back\\slash\ttab\u0001".to_json
p JSON.dump({ "a" => 1 })
p JSON.parse("[1, 2]", object_class: Hash)
p JSON.parse('{"a":1}', object_class: Struct.new(:h) { def []=(k, v); (self.h ||= {})[k] = v; end })
begin
  JSON.parse("{bad json}")
rescue JSON::ParserError => e
  p e.class
end
begin
  JSON.generate(0.0 / 0)
rescue JSON::GeneratorError => e
  p e.class
end
p JSON.parse("123456789012345678901234567890")
p JSON.parse('"😀"')
big = (1..200).map { |i| { "id" => i, "name" => "item#{i}", "tags" => %w[a b c], "v" => i * 1.5 } }
s = JSON.generate(big)
p s.size, JSON.parse(s) == big
p JSON.parse(JSON.generate("x" * 10_000)).size
class Pt
  def initialize(x, y) = (@x, @y = x, y)
  def to_json(*a) = { "x" => @x, "y" => @y }.to_json(*a)
end
p [Pt.new(1, 2)].to_json
p JSON.generate({ 1 => 2, nil => 3, sym: 4 })
p JSON.parse("[]", freeze: true).frozen?
p JSON.load('{"x": [1]}')
