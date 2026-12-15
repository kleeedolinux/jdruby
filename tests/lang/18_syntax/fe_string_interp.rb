class Tos
  def to_s = "TOS"
end
class NoTos
  def to_s = 42
end
p "#{Tos.new}", "a#{nil}b", "#{:sym}#{1.5}#{[1, 2]}#{{ a: 1 }}"
s = "#{NoTos.new}"
p s.start_with?("#<NoTos")
x = 3
p "#{x}#{x}", "#{x > 2 ? "big" : "small"}", "#{"#{x}"}", "pre #{x; x + 1} post"
p "tab:\t|", "nl\\n", "u:\u00e9", "oct:\101", "hex:\x41", "ctrl:\cA".bytes
p "#{}".empty?, "#{nil}".frozen?, "a" "#{x}" "c"
sym = :"dyn_#{x}"
p sym, sym.class, %s{plain}
re = /#{x}\d/
p re, re.source, "33" =~ re
p "%s-%s" % %w[a b], "%{a}+%{b}" % { a: 1, b: 2 }, "%<n>.2f" % { n: 1.5 }
w = "world"
p "hello #{w.upcase} #{w.length * 2}"
p 'single #{w}', "dq \#{w}"
p "a\
b"
p "#{1}#{2}".length
str = "x"
str2 = "#{str}"
str2 << "y"
p str, str2
p "#@missing_ivar|"
@iv = :ivv
$gv = :gvv
p "#@iv|#$gv"
p "emoji 😀".length, "emoji 😀".bytesize
p "caf\u00e9" == "café", "\u{63 61 66}"
p "%c%c" % [72, "i"], "%5.1s|" % "abc", "%-+5d|" % 3, "%#o" % 8, "%e" % 0.0
p "abc" + 1.to_s, "abc" * 2, "a,b".split(",", 2), "abc".chars.map(&:ord).sum
