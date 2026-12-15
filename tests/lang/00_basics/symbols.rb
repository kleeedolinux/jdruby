def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [:abc, :"with space", :"9x", :a?, :b!, :c=, :+, :[], :[]=, :<=>, :@iv, :@@cv, :$g, :A, :"", :"foo-bar"] }
t { [:abc.to_s, :abc.length, :abc.upcase, :abc <=> :abd, :a.succ, :abc[1], :abc.to_proc.call("x")] }
t { [:abc.start_with?("a"), :abc.end_with?("c"), :a.frozen?, :abc.inspect, %i[a b c], %s{sym}, :"a#{1}b", "str".to_sym.equal?(:str)] }
t { [:abc == :abc, :abc.equal?(:abc), :a.object_id == :a.object_id, :abc.size, :Abc.capitalize, :aBc.swapcase, :abc.encoding.to_s, :"é".encoding.to_s] }
t { [Symbol.all_symbols.size > 100, :abc.empty?, :"".empty?, :abc.match?(/b/), :abc =~ /c/, :abc.name, :abc.name.frozen?, :abc.to_sym] }
t { [%w[b a c].map(&:to_sym).sort, [:b, :a].sort, [:a, :b].include?(:a), {a: 1}.key?(:a), :a.respond_to?(:to_proc)] }
