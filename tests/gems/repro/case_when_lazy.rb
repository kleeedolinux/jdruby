# `when A, B, C` must evaluate the patterns left to right and stop at the first match
# (CRuby): Arel's build_quoted has `when Arel::Nodes::Node, ..., ActiveModel::Attribute`
# and is used without ActiveModel loaded - 247 activerecord errors (Arel tests),
# "uninitialized constant Arel::Nodes::ActiveModel" (std7). Expected: :node, :int, ok
def q(o)
  case o
  when Symbol, Integer, Undefined::Thing then :hit
  else :miss
  end
end
p((case :x when Symbol, Nope::X then :node end))
p((case 1 when Integer, Missing then :int end))
p q(:a)
puts "ok"
