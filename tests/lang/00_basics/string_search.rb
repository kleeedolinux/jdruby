def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { ["hello".index("l"), "hello".index("l", 3), "hello".rindex("l"), "hello".index("z"), "hello".index(/l+/)] }
t { ["hello".start_with?("he"), "hello".start_with?("x", "h"), "hello".end_with?("lo"), "hello".start_with?(/h.l/)] }
t { ["hello".include?("ell"), "hello".count("l"), "hello".count("a-z", "^l"), "hello world".count("lo")] }
t { ["a,b,,c".split(","), "a,b,,c,,".split(","), "a,b,,c,,".split(",", -1), " a  b ".split, "abc".split(""), "a b c".split(" ", 2)] }
t { ["a1b2c3".split(/\d/), "a1b2".split(/(\d)/), "".split(","), "abc".partition("b"), "abcbd".rpartition("b"), "abc".partition("x")] }
t { ["hello".sub("l", "L"), "hello".gsub("l", "L"), "hello".gsub(/l/) { |m| m.upcase }, "hello".gsub(/(l)/, '<\1>'), "a-b".gsub("-", "\\\\")] }
t { ["hello".tr("el", "ip"), "hello".tr("a-y", "b-z"), "hello".delete("l"), "aaabbb".squeeze, "aaabbbc".squeeze("a"), "hello".tr_s("l", "r")] }
t { ["hello world".scan(/o/), "a1b22".scan(/\d+/), "k=v; a=b".scan(/(\w)=(\w)/), "abc".each_char.to_a] }
t { ["hello" =~ /ll/, "hello" !~ /z/, "hello".match?(/h/), "hello".match(/l(l)/)[1]] }
t { ["hello".sub!("z", "y"), "hello".gsub!("z", "y"), "hi".replace("yo")] }
