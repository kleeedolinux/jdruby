require "strscan"

s = StringScanner.new("3.14 + foo_bar * (42 - x1) ; héllo wörld")
toks = []
until s.eos?
  if s.skip(/\s+/)
    next
  elsif (t = s.scan(/\d+\.\d+/))
    toks << [:float, t]
  elsif (t = s.scan(/\d+/))
    toks << [:int, t]
  elsif (t = s.scan(/[a-z_][a-z_0-9]*/))
    toks << [:ident, t]
  elsif (t = s.scan(/\p{L}+/))
    toks << [:word, t, s.pos, s.charpos]
  else
    toks << [:op, s.getch]
  end
end
p toks
s = StringScanner.new("key: value\nother: 12\n")
p s.scan(/(?<k>\w+): (?<v>\w+)/), s[:k], s[:v], s[1], s.matched_size, s.pre_match, s.post_match
p s.named_captures
p s.scan_until(/\n/), s.pos, s.check(/\w+/), s.pos, s.match?(/other/), s.rest
p s.skip_until(/12/), s.peek(1), s.unscan.pos
p s.exist?(/\n/), s.search_full(/\n/, false, false)
s.terminate
p s.eos?, s.rest_size
s.string = "abc"
p s.scan("ab"), s.scan("x"), s.scan("c"), s.matched?
s.reset
p s.scan(/a/), s.beginning_of_line?, s.inspect
p StringScanner.new("test string").scan(/\w+/)
s = StringScanner.new("a,b,,c")
r = []
r << s.scan(/[^,]*/) while s.scan(/,/) || r.empty? || !s.eos?
p r
begin
  StringScanner.new("x").unscan
rescue => e
  p e.class
end
p s.captures, s.values_at(0)
s = StringScanner.new("Fri Dec 12 1975 14:39")
p s.scan(/(\w+) (\w+) (\d+) /), s.captures, s.size, s[3]
