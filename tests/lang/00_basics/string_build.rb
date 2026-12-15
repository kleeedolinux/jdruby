def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { s = +""; 5.times { |i| s << i.to_s }; s << "!" ; [s, s.length, s.frozen?] }
t { s = String.new("abc", capacity: 100); s << "d"; [s, s.encoding.name] }
t { [["a", "b"].join, [1, [2, 3]].join("-"), "a" "b" 'c', "x" * 0, "ab" * 3, "%s" % "z", "a".concat("b", "c")] }
t { [+"abc" << 100, "abc".prepend("x", "y"), "hello"[1..].insert(0, "J"), "abc".dup.replace("q"), "ab".freeze.dup.frozen?] }
t { s = "hello world"; [s.sub!("o", "0"), s, s.gsub!(/o/, "0"), s, s.squeeze!("l"), s.delete!("0"), s] }
t { s = +"MiXeD"; [s.upcase!, s, s.downcase!, s.swapcase!, s.capitalize!, s, s.capitalize!] }
t { s = +"  pad  "; [s.strip!, s, s.strip!, s.lstrip!, s.rstrip!] }
t { s = +"abc"; s.setbyte(0, 65); [s, s.getbyte(1), s.byteslice(1..), s.bytesplice(0, 1, "Z")] }
t { [("a".."e").to_a.join, ("aa".."ad").to_a, "a".upto("e").select { _1 > "b" }, "az".next, "Zz".next, "a9".next, "-9".succ] }
t { "abc".freeze << "d" }
t { [String.new.frozen?, "lit".frozen?, String("x"), String(1), String(nil), String([1])] }
