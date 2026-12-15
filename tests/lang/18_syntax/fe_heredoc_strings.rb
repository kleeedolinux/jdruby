name = "world"
a = <<~EOS
  Hello, #{name}!
    indented #{1 + 1}
  tab\there
EOS
p a
b = <<-'RAW'
    raw #{name} \n
    RAW
p b
c = <<~A.upcase + <<~B
  first
A
  second
B
p c
def m(x, y) = [x, y]
p m(<<~X, <<~Y)
  xx
X
  yy
Y
d = <<~EOS.lines.map(&:strip)
  one
  two
EOS
p d
e = <<~EOS

  blank first

EOS
p e
f = <<~EOS
  #{"interp"} at start
    deeper
EOS
p f
g = "line1
line2"
p g
h = "multi" \
    "part" \
    'string'
p h
i = "a#{}b"
p i
j = "nested #{"inner #{1 + 2}"} done"
p j
@iv = 1
$gv = 2
p "#@iv #$gv"
p "\#{not}", '\n', "\\n", "\"q\"", "a\
b"
p "%s and %p" % ["s", "s"], "%-5d|" % 3, "%08.3f" % 3.14159, "%c" % 65, "%%"
p "abc".tr("a-c", "x"), "hello world".split, "a,b,,c".split(","), "a,b,,c".split(",", -1)
p "Hello"[1..3], "Hello"[1, 2], "Hello"[-1], "Hello"[10], "hello".sub(/l/) { _1.upcase }, "hello".gsub("l", "L")
p "snake_case_word".split("_").map.with_index { |w, i| i.zero? ? w : w.capitalize }.join
p "abc".each_char.to_a, "abc".bytes, "a-b-c".partition("-"), "a-b-c".rpartition("-")
p "x".center(5, "*"), "x".ljust(3, "."), "x".rjust(3), "  y  ".strip, "aaa".squeeze, "abc".succ, "az".next
p "ruby" <=> "rubx", "a" * 0, "abc".start_with?("ab"), "abc".end_with?("bc"), "abc".include?("d")
p "%.2e" % 12345.678, "%x" % 255, "%b" % 5, "%+.1f" % -2.25, format("%3s|%-3s|", "a", "b")
s = +""
s << "a" << "b"
s.concat("c", "d")
s.prepend(">")
p s, s.length, s.reverse, s.frozen?
p "Ünïcödé".upcase, "ß".upcase, "İ".downcase.bytes.size, "日本語".chars, "日本語".bytesize
