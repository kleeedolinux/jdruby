# frozen_string_literal: true
# Frozen string literals (cg22: per-site fstring cache in every tier).

def lit = "hello"
def lit2 = "hello"
def other = "world"

a = []
3.times { a << lit }
p a.map(&:object_id).uniq.size
p lit.equal?(lit2)
p lit.frozen?, other.frozen?
p lit.equal?(other)

def mut
  s = "abc"
  s << "d"
rescue FrozenError => e
  e.message
end
p mut
p (+"abc").frozen?
p "abc".dup.frozen?

def keys
  h = { "a" => 1, "b" => 2 }
  s = 0
  10.times { |i| s += h[i.even? ? "a" : "b"] }
  s
end
p keys

def cmp(x)
  case x
  when "a" then 1
  when "b" then 2
  else 3
  end
end
p [cmp("a"), cmp(+"b"), cmp("c")]

i = 0
r = []
while i < 3
  r << "x".object_id
  i += 1
end
p r.uniq.size
p "#{1}x".frozen?
p "lit".freeze.equal?("lit")
