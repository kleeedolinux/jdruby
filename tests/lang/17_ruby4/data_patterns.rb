def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
Pt = Data.define(:x, :y)
def where(pt) = case pt
  in {x: 0, y: 0} then :origin
  in {x: 0} then :y_axis
  in Pt[x, 0] then :x_axis
  in Pt(x:, y:) if x == y then :diagonal
  else :elsewhere
end
t { [where(Pt.new(0, 0)), where(Pt.new(0, 5)), where(Pt.new(3, 0)), where(Pt.new(2, 2)), where(Pt.new(1, 2))] }
config = {db: {user: "admin", pass: "x", port: 5432}, mode: "dev"}
case config
in {db: {user: String => user, port: Integer => port}, mode: "dev" | "test" => mode}
  p [user, port, mode]
end
res = [[:ok, 1], [:err, "bad"], [:ok, 2]].map do |r|
  case r
  in [:ok, Integer => n] then n * 10
  in [:err, msg] then "E:#{msg}"
  end
end
p res
[1, [2, 3]] => [a, [b, c]]
p [a, b, c]
h = {name: "x", extra: 1}
case h
in {name: String => nm, **rest} then p [nm, rest]
end
case [1, 2, 3, 4]
in [first, *mid, last] then p [first, mid, last]
end
case {k: nil}
in {k: nil} then p :nil_val
end
