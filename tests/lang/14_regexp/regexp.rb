p "hello world" =~ /wor/, $~[0], $`, $', "x" =~ /y/, $~
m = "John Smith 42".match(/(?<first>\w+) (?<last>\w+) (?<age>\d+)/)
p m[:first], m["last"], m[3], m.pre_match, m.names, m.captures, m.named_captures, m.to_a, m.begin(0), m.end(:age)
if "2024-01-15" =~ /(\d+)-(\d+)-(\d+)/
  p $1, $2, $3, $~.captures.map(&:to_i), Regexp.last_match(1)
end
p "a1b22c333".scan(/\d+/), "a1b22".scan(/([a-z])(\d+)/), "hello".gsub(/l+/) { |x| x.upcase }, "hello".gsub(/(l)/, '<\1>'), "a b".sub(/(?<w>\w)/, '\k<w>\k<w>')
p "hello world".gsub(/o/, "o" => "0"), "path/to/file".split("/"), "a1b2".split(/\d/), "abc".match?(/b/), "abc" !~ /z/, /b/.match("abc").post_match
p "The Quick".scan(/[A-Z]/), "foo.bar".tr(".", "_"), "x-y".gsub("-") { "+" }, "aaa".sub(/a/) { $&.upcase }, "CASE" =~ /case/i, /a.c/m.match?("a\nc")
p /(\d+)/.match("ab12cd345")[1], "ab12cd345"[/\d+/], "ab12cd345"[/([a-z]+)(\d+)/, 2], "ab12".slice(/\d+/), "test123".match(/\d+/).to_s, "t".match(/x/)
re = Regexp.new("h(.)l", Regexp::IGNORECASE)
p re, re.source, re.options, re =~ "HELLO", $1, Regexp.escape("a.b*c"), Regexp.union("a", /b/i), re.match?("x"), /x/ == /x/, re.inspect, /a\/b/.source
p "foo bar baz".gsub(/\b(\w)/) { $1.upcase }, "snake_case_word".gsub(/_(\w)/) { $1.upcase }, "CamelCaseWord".gsub(/([A-Z])/) { "_" + $1.downcase }.sub(/^_/, "")
p "a,b;c".split(/[,;]/), "1,2,,3,,".split(","), "1,2,,3,,".split(",", -1), " a  b ".split(" "), "abc".split(""), "a b c".split(" ", 2), "abc".partition("b"), "a.b.c".rpartition(".")
case "hello123"
when /^\d+$/ then puts "digits"
when /^[a-z]+\d+$/ then puts "alnum"
end
p "x".match(/(?<n>y)?/)[:n], "ab".match(/(a)(z)?/).to_a, "日本語テキスト".scan(/\p{Han}+/), "über" =~ /\w+/, "aAbB".scan(/[[:upper:]]/), "a\nb" =~ /^b$/
p "hello world".each_char.select { |c| c =~ /[aeiou]/ }.join, "2 + 3".gsub(/\d/) { |d| (d.to_i * 2).to_s }, "abab".index(/b/, 2), "abab".rindex(/a/), "ab" * 2 =~ /(ab)\1/
words = "the quick brown fox".scan(/\w+/)
p words.map(&:capitalize).join(" "), words.grep(/o/), words.grep_v(/o/), words.grep(/^(.)/) { $1 }, "%s-%s" % "a b".match(/(\w) (\w)/).captures
