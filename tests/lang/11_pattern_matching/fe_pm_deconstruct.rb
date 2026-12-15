class Pt
  attr_reader :x, :y
  def initialize(x, y) = (@x, @y = x, y)
  def deconstruct
    $dc += 1
    [x, y]
  end
  def deconstruct_keys(keys)
    $dk << keys
    { x:, y: }
  end
end
$dc = 0
$dk = []
case Pt.new(1, 2)
in [0, _] then p :a
in [1, 0] then p :b
in [1, 2] then p :c
end
p $dc
case Pt.new(3, 4)
in { x: 0 } then p :no
in { x:, y: } then p [x, y]
end
p $dk
case Pt.new(5, 6)
in { x:, **rest } then p [x, rest]
end
p $dk.last
case Pt.new(7, 8)
in Pt(x:, y: 8) then p x
end
case [Pt.new(1, 1), Pt.new(2, 2)]
in [Pt[a, _], Pt[b, _]] then p [a, b]
end
p((Pt.new(0, 0) in [0, 0]), (Pt.new(0, 0) in { x: 1 }))
h = { name: "x", tags: [:a, :b] }
case h
in { name: String => n, tags: [*, :b, *] } then p n
end
deep = { k: { j: [1, { z: 3 }] } }
result = case deep
         in { k: { j: [_, { z: Integer => zz }] } } then zz
         end
p result
p(case 5
  in Integer | Float => num then num * 2
  end)
arr = [1, "two", :three, 4.0, nil, [5]]
p arr.map { |e|
  case e
  in Integer then :int
  in String then :str
  in Symbol then :sym
  in Float then :flt
  in nil then :nil
  in [Integer] then :arr1
  end
}
