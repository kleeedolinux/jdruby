s = "hello"
p s.length, s.upcase, s.capitalize, s.reverse, s * 2, s + " world"
p s[0], s[-1], s[1, 3], s[1..], s[10], s[1..-2]
p "a,b,c".split(","), "a b  c".split, "abc".chars, "abc".bytes
p "Hello %s, you are %d" % ["Bob", 30], format("%05.2f|%-5s|%+d|%x", 3.14159, "ab", 5, 255)
name = "World"
puts "Hello, #{name}! #{1 + 2} #{[1, 2]} #{nil} #{:a}"
p "abc" <=> "abd", "a" == "a", "a".eql?("a"), "a".equal?("a")
p "hello world".sub("o", "0"), "hello world".gsub("o", "0"), "hello".tr("el", "ip")
p "  pad ".strip, "x".center(5, "*"), "x".ljust(3) + "|", "x".rjust(3, "0")
p "hello".start_with?("he"), "hello".end_with?("lo"), "hello".include?("ell"), "hello".index("l")
p "abc".succ, "az".succ, "zz".succ, "a".ord, 97.chr
p "line1\nline2".lines, "CamelCase".swapcase, "abc".each_char.to_a
t = +"mutable"
t << " string" << "!"
p t, t.frozen?, "lit".frozen?, :sym.to_s, "str".to_sym
p "ünïcödé".length, "ünïcödé".bytesize, "ünïcödé".reverse, "日本語".chars
p "abc".encoding.to_s, "aé".inspect, "\x00\x01".inspect, "q\"uote".inspect
p "hello"*0, "".empty?, "abc".freeze.frozen?, "12abc".to_i, "3.7xyz".to_f, "abc".to_i
p "a-b_c d".split(/[-_ ]/), "hello" =~ /ll/, "title case".split.map(&:capitalize).join(" ")
