def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [/a+/.match("caaat")[0], /(\d+)-(\d+)/.match("10-20").captures, /(?<y>\d{4})-(?<m>\d\d)/.match("2024-05").named_captures, /x/.match("abc")] }
t { m = /(\w+)@(\w+)\.com/.match("mail bob@site.com now"); [m.pre_match, m.post_match, m[1], m[2], m.begin(0), m.end(1), m.offset(2), m.size, m.to_a, m.values_at(1, 2)] }
t { ["foo bar baz".scan(/\w+/), "a1b2c3".scan(/[a-z]\d/), "k1=v1,k2=v2".scan(/(\w+)=(\w+)/), "aaa".scan(/a*/), "".scan(/x/)] }
t { ["hello world".gsub(/o/, "0"), "hello".gsub(/l/) { $&.upcase }, "john smith".gsub(/(\w+) (\w+)/, '\2, \1'), "a.b.c".gsub(".", "-"), "abc".gsub(/b/, "b" => "B")] }
t { ["2024-01-15".sub(/(?<y>\d+)-(?<m>\d+)-(?<d>\d+)/, '\k<d>/\k<m>/\k<y>'), "aaa".sub(/a/) { "b" }, "path/to/file".split("/", 2), "CSV,data;mixed".split(/[,;]/)] }
t { [/abc/i.match?("ABC"), /a.c/m.match?("a\nc"), /a b c/x.match?("abc"), /\Aab\z/.match?("ab"), /^b/.match?("a\nb"), /\bcat\b/.match?("a cat sat")] }
t { [Regexp.escape("a.b*c"), Regexp.union("a", "b.c"), Regexp.union(/x/, /y/i), Regexp.new("a+b").source, /x/i.options, /x/.inspect, /a\/b/.to_s, /(?<n>.)/.names] }
t { ["test123" =~ /\d/, $~[0], $`, $', "no" =~ /\d/, $~, "abc" =~ /(b)/ && $1, "xyz".match(/(?<first>x)/) && $~[:first]] }
t { if /(?<word>\w+) (?<num>\d+)/ =~ "item 42" then [word, num] end }
t { ["ab12cd".tr("0-9", ""), "hello"[/l+/], "hello"[/(h)(e)/, 2], "phone: 555-1234".slice(/\d{3}-\d{4}/), "aAbB".swapcase.scan(/[A-Z]/)] }
t { ["über straße".scan(/\w+/), "日本 語".split, "café".match?(/\p{L}+/), "a1_b".scan(/\W/), "tab\there" =~ /\s/, "x" * 3 =~ /x{3}/] }
t { [/(a)|(b)/.match("b").to_a, /(a)?b/.match("b")[1], "abcabc".index(/c/, 3), "abcabc".rindex(/b/), "aBc".match(/b/i).pre_match, /[[:alpha:]]+/.match("héllo1")[0]] }
