require "oj"
p Oj.dump({ "a" => [1, 2.5, nil, true], "b" => "s" }, mode: :compat)
p Oj.load('{"x":[1,{"y":"z"}],"f":1.5e3}')
p Oj.load('{"k":1}', symbol_keys: true)
p Oj.generate([1, "two"]), Oj.dump(nil)
