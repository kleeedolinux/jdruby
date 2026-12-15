require "json"

p JSON::VERSION.is_a?(String)
p JSON.parse('{"a": [1, 2.5, -3, 1e3, 1.5E-2, true, false, null, "x\\u00e9\\n\\ud83d\\ude00"]}')
p JSON.parse('{"a":1, "b": {"c": [ ]}, "d": {}}', symbolize_names: true)
p JSON.parse("123456789012345678901234567890"), JSON.parse("-0"), JSON.parse("-0.0"), JSON.parse("0.1")
p JSON.parse("12345678901234567.5"), JSON.parse("1.7976931348623157e308")
p JSON.parse('"\\/\\b\\f\\r\\t\\"\\\\"')
p JSON.parse("[NaN, Infinity, -Infinity]", allow_nan: true).map(&:to_s)
p JSON.parse("[1,2,]", allow_trailing_comma: true)
p JSON.parse("// c\n[1, /* x */ 2]")
p JSON.parse('{"a":"b"}', freeze: true).frozen?
p JSON.parse('{"json_class":"Range","a":[1,2,false]}')
p JSON.parse("[1]", object_class: nil)
r = JSON.parse('{"a":[1,{"b":2}]}', on_load: proc { |x| x.is_a?(Integer) ? x * 10 : x })
p r

[
  "", " ", "[", "[1", "[1,", "[1 2]", "{", '{"a"', '{"a":', '{"a":1', '{"a" 1}', '{1:2}', '{"a":1,}',
  "nul", "tru", "fals", "NaN", "Infinity", "-Infinity", "01", "-", "1.", "1e", "1.e5", ".5", "+1",
  '"abc', "\"a\nb\"", '"\\x"', '"\\u12"', '"\\ud83d"', '"\\ud83d\\u0041"', "[1]x", "[1] [2]",
  "/* abc", "/x", "\n\n  [1,\n   ?]", "[\"é\"x]", "{\"a\":1,\"a\":2}", "é",
].each do |s|
  begin
    p JSON.parse(s)
  rescue JSON::ParserError => e
    p [e.class, e.message]
  end
end
begin
  JSON.parse("[[[1]]]", max_nesting: 2)
rescue JSON::NestingError => e
  p [e.class, e.message]
end
begin
  JSON.parse('{"a":1,"a":2}', allow_duplicate_key: false)
rescue JSON::ParserError => e
  p e.message
end
p JSON.parse('{"a":1,"a":2}', allow_duplicate_key: true)
p JSON.parse('{"a":1.25}', decimal_class: Float)

obj = { "name" => "x", :sym => [1, 2.5, nil, true], "nested" => { "k" => "vé\n\"" }, 3 => 1e20, "f" => 1.0 / 3, "big" => 2**70 }
puts JSON.generate(obj)
puts obj.to_json
puts JSON.pretty_generate(obj)
puts JSON.pretty_generate([]), JSON.pretty_generate({}), JSON.pretty_generate([[], {}, [1]])
puts JSON.dump(obj)
puts JSON.generate("a b</script>", script_safe: true)
puts JSON.generate("é", ascii_only: true)
puts JSON.generate([1, 2], array_nl: "\n", indent: "  ")
puts [1, "a", nil].to_json, "s".to_json, nil.to_json, 1.5.to_json, :sym.to_json, 10.to_json
begin
  JSON.generate(Float::NAN)
rescue JSON::GeneratorError => e
  p [e.class, e.message]
end
puts JSON.generate([Float::NAN, Float::INFINITY], allow_nan: true)
begin
  JSON.generate("\xff")
rescue JSON::GeneratorError => e
  p [e.class, e.message]
end
S = Struct.new(:a, :b)
class Foo
  def to_json(*a) = { "foo" => 1 }.to_json(*a)
end
puts JSON.generate([Foo.new, S.new(1, 2).to_h])
puts JSON.generate(Object.new).start_with?('"#<Object')
p JSON.load('{"a": 1}'), JSON.load(nil), JSON.load("")
p JSON('[1,2]'), JSON([1, 2])
p JSON.parse(JSON.generate("\u0000\u001f\u007f"))
p JSON.load_file(__FILE__) rescue p $!.class
puts({ a: 1 }.to_json(space: " ", object_nl: "\n", indent: "\t"))
s = JSON::State.new(indent: "  ")
p s.indent, s.space, s.max_nesting, s.depth, s.allow_nan?, s.ascii_only?
puts JSON.fast_generate([1, { "a" => 2 }])
p JSON.parse('"é"').encoding
p JSON.generate("abc").encoding
