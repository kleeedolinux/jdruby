gem "json"
require "json"
p JSON.parse('{"a":[1,2.5,null,"é"]}'), JSON.generate({ "x" => [1, nil] }), { a: 1 }.to_json
puts JSON.pretty_generate({ "a" => { "b" => [1] } })
