p :a, :"b c", :"#{1}x", :a?, :b!, :c=, :[], :[]=, :<=>, :==, :===, :=~, :!, :!=, :+@, :-@, :**, :<<
p %i[a b], :a.to_proc.call("x") rescue p $!.class
p :abc.length, :abc.upcase, :abc <=> :abd, :a.succ, :abc[1], :"".empty?, :a.to_s.frozen?
p "str".to_sym, "with space".to_sym.inspect, :sym.inspect, :"9x".inspect, :"foo=".inspect, :"@iv".inspect, :"$g".inspect
p %w[b a c].map(&:to_sym).sort, [:b, :a].sort, :a.frozen?, :a.equal?(:a), "a".to_sym.equal?(:a)
h = { "k" => 1, k: 2 }
p h["k"], h[:k], h.keys.map(&:class)
p :a.respond_to?(:to_proc), %s(x y).class
def meth_sym = __method__.class
p meth_sym
p Symbol === :x, :x.is_a?(Comparable), [:x, "x"].map(&:to_s).uniq
p :"quoted\"sym", :'single quoted', :"é"
