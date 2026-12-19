require "strscan"
p (StringScanner.new("a").scan(Regexp.allocate) rescue $!.class)
s = StringScanner.new("ab")
s.scan(/(?<letter>.)/)
p [s[1.0], s.values_at("letter", :letter, -1)]
begin
  s.values_at([])
rescue => e
  p [e.class, e.message]
end
p [s.scan_byte, s.inspect]
begin
  s[:letter]
rescue => e
  p [e.class, e.message]
end
begin
  s << 65
rescue => e
  p e.class
end
p StringScanner.instance_method(:pointer=) == StringScanner.instance_method(:pos=)
empty = StringScanner.allocate
p [:pos, :string, :matched?, :post_match, :charpos, :fixed_anchor?, :eos?, :named_captures].map { |op|
  begin empty.send(op); rescue => e; [e.class, e.message]; end
}
p StringScanner.new("ok", {fixed_anchor: true}).fixed_anchor?
scan = StringScanner.new("abc", fixed_anchor: true)
scan.scan(/(?<letter>.)/)
[scan, scan.dup, scan.clone].each do |copy|
  p [copy.fixed_anchor?, copy.named_captures, copy[1], (copy[:letter] rescue $!.class), copy.pos]
end
scan.terminate
p scan.peek(-1)
p (StringScanner.new("test", unknown: true) rescue $!.message)
p [:clear, :peep, :empty?].map { |name| empty.respond_to?(name) }
[false, true].each do |fixed|
  scan = StringScanner.new("ab12cd", fixed_anchor: fixed)
  scan.pos = 2
  p [scan.check(/(?<=(ab))\d+/), scan[1], scan.pos]
  p [scan.scan_until(/(c)/), scan[1], scan.pos, scan.pre_match]
  scan.unscan
  p [scan.skip_until("d"), scan.matched, scan.pos]
end
%w[EUC-JP UTF-8 UTF-16BE].each do |enc|
  scan = StringScanner.new("あx".encode(enc))
  p [scan.getch.bytes, scan.pos, scan.charpos, scan.getch.bytes, scan.charpos]
end
s.string = "ab"
pattern = /(?<option>a)|(?<option>b)/
3.times { p [s.scan(pattern), s[:option], s.named_captures] }
s.reset
p s.named_captures
%w[-0x!! +0xff -0xfe 0X02 +9 - b22].each do |text|
  s.string = text
  p [s.scan_integer(base: 16), s.matched, s.pos]
end
begin
  StringScanner.new("42".encode("UTF-16BE")).scan_integer
rescue => e
  p e.class
end
