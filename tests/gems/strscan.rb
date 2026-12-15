gem "strscan"
require "strscan"
s = StringScanner.new("3.14 abc")
p s.scan(/\d+/), s.scan(/\./), s.scan_integer, s.skip(/\s+/), s.rest, s.eos?
