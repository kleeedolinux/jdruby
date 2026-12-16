# inspect / dump / encode of UTF-16/32 strings (rspec-expectations eq failure messages)
s = "abc".encode("UTF-16LE")
p s
p s.inspect.encoding
p "héllo\n".encode("UTF-16BE")
p "aあ".encode("UTF-32LE")
p s.encode("UTF-8")
p [s]
p({ s => 1 })
puts s.inspect
p "\xff\xfe".force_encoding("UTF-16LE")
p "abc".encode("UTF-16")
p "a😀\"\\\#{x}\t".encode("UTF-16LE")
p "a😀".encode("UTF-32BE")
p "\x00\xd8a\x00".force_encoding("UTF-16LE")
p "abc".force_encoding("UTF-16BE")
p "a".encode("UTF-16LE") + "\x00".force_encoding("UTF-16LE")
x = "ab".encode("UTF-16LE")
p "#{x.inspect} done"
