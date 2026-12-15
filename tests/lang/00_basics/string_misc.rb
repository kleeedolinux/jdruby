def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { ["hello world".each_line.to_a, "a\nb\nc".lines, "a\nb".each_line.map(&:chomp), "abc".each_byte.to_a] }
t { ["abc".insert(1, "X"), "abc".prepend("<"), "abc".concat("d", "e"), +"abc" << "d" << 101] }
t { ["hello".freeze.frozen?, "abc".dup.frozen?, String.new("abc").frozen?, String.new.encoding.to_s, "x".encoding.to_s] }
t { ["abc".force_encoding("ASCII-8BIT").encoding.to_s, "abc".valid_encoding?, "abc".ascii_only?, "é".ascii_only?] }
t { ["abc".to_sym, "12abc".to_i, "0x1f".hex, "777".oct, "1.5e2".to_f, "abc".to_i, "-12".to_i, "1_000".to_i, "12".to_r, "1.5".to_c] }
t { ["ab".between?("aa", "ac"), "b".clamp("a", "c"), "hello"*0, "abc".upto("abe").to_a, "a".ord.chr] }
t { ["Hello World".each_grapheme_cluster.count, "abc".each_char.with_index.map { |c, i| c * i }.join, "abc".bytes.map { |b| b + 1 }.pack("c*")] }
t { ["hello world".delete("lo"), "hello".squeeze("l"), "hello"=~/x/, "Hello".swapcase.swapcase] }
t { ["%s" % :sym, "abc".intern] }
t { :abc.to_proc.call("x") }
t { [" a b ".split(" "), "a-b_c d".tr("-_", "  ").split, "CamelCaseString".gsub(/([A-Z])/) { "_" + $1.downcase }.sub(/^_/, "")] }
