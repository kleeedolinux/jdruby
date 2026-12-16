# String#succ carries across separators only into the same kind of character
# (rspec-core: 10 groups named "Collision" -> "Collision_10").
p %w[Collision_9 a_9 1.9.9 a-9 zz99 a9 Az Zz -9 _9 9_9 a_z x.zz 9.9 abc_9z ab-zz 1.z <<koala>> *** a.9.z 9.a.z Z_9_z zZ9].map(&:succ)
s = +"Item_9"
s.succ!
p s
p ("a_8".."a_11").to_a
p "Collision".then { |b| (1..11).map { |n| n == 1 ? b : "#{b}_#{n}" } }.each_cons(2).all? { |x, y| x == "Collision" || x.succ == y }
