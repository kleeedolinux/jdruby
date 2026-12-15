def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { ["hello".upcase, "HeLLo".downcase, "hello world".capitalize, "HeLLo".swapcase] }
t { ["abc".upcase!, "ABC".upcase!, "Abc".downcase!, "abc".capitalize!, "Abc".capitalize!] }
t { ["ÄÖÜ".downcase, "straße".upcase, "ǅ".downcase, "i".upcase(:turkic)] }
t { ["abc".casecmp("ABC"), "abc".casecmp("abd"), "abc".casecmp?("ABC"), "a".casecmp(1)] }
t { ["hello"[1], "hello"[1, 3], "hello"[1..], "hello"[-3..], "hello"[10], "hello"[5], "hello"[5, 2], "hello"["ll"], "hello"[/l+/]] }
t { ["hello".slice(0, 2), "hello".chars, "hello".bytes.first(2), "héllo".length, "héllo".bytesize] }
t { s = +"hello"; s[0] = "J"; s }
t { s = +"hello"; s[1..2] = "EY"; s }
t { s = +"hello"; s["ll"] = "LL"; s }
t { s = +"hello"; s[10] = "x"; s }
