def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { "hello world" =~ /(o)(\s)(w)/; [$~[0], $1, $2, $3, $`, $', $+, Regexp.last_match(1), Regexp.last_match.begin(0)] }
t { "abc".match(/(?<x>b)/); [$~[:x], $~.names, $~.pre_match, $~.post_match] }
t { ["a1b2".gsub(/\d/) { ($&.to_i * 2).to_s }, "a1b2".sub(/(\d)/) { "<#{$1}>" }, "aaa".gsub(/a/).with_index.map { |m, i| i }, "x-y".gsub(/(?<c>\w)/, '[\k<c>]')] }
t { ["2024-05-06".scan(/\d+/) { |d| }, "a b c".scan(/\w/).size, "key: val".match(/(\w+): (\w+)/).captures, "no".match(/(x)?/).captures] }
t { [/\d{3}/.match?("12"), /\d{3}/ === "123", /x/ =~ "y", "abc" !~ /d/, (/(a)(b)?/.match("a")).to_a, /a/.match("bab", 2)] }
t { md = /(\d)(\d)/.match("x12y"); [md.begin(1), md.end(2), md.offset(0), md.byteoffset(0), md.values_at(1, 2), md.to_a.size, md.string, md.regexp] }
t { [Regexp.escape("1+1=2?"), Regexp.union("a.b", /c/), Regexp.new("a.c", Regexp::IGNORECASE).match?("ABC"), /a/ix.options, Regexp.new("x", "i").inspect] }
t { [("aaa" =~ /a{2,}/), "foo.bar".split(/\./), "a,b;c".split(/[;,]/, 2), "CamelCase".gsub(/(?<!^)([A-Z])/, '_\1').downcase, "tEsT".swapcase] }
