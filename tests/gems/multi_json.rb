# multi_json: adapter selection, load/dump, symbolize_keys, ParseError
require "multi_json"
p MultiJson.adapter.name
p MultiJson.load('{"a":[1,2.5,null,true]}'), MultiJson.load('{"a":1}', symbolize_keys: true)
p MultiJson.dump({ "x" => [1, nil] }), MultiJson.dump({ b: 1 }, pretty: true)
begin
  MultiJson.load("{bad")
rescue MultiJson::ParseError => e
  p e.class
end
MultiJson.use(:json_gem)
p MultiJson.adapter.name
