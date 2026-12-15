# rubocop (rubocop-ast node_pattern/node.rb:209 Subsequence#arity): "bad value for range".
#   min, max = children.map { |c| c.arity_range.minmax }.transpose.map(&:sum); min..max
# CRuby: [1, Infinity] / [0, 0] / [[1, 0], [Infinity, 0]] / [1, Infinity] / 1..Infinity / [2, 2]
r = (1..Float::INFINITY)
p r.minmax, (0..0).minmax
t = [r.minmax, (0..0).minmax].transpose
p t, t.map(&:sum)
min, max = t.map(&:sum)
p(min..max)
p [(1..1).minmax, (1..1).minmax].transpose.map(&:sum)
