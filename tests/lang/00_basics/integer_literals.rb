def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [0b1010, 0o17, 017, 0xff, 1_000_000, 1e3, 1.5e-3, 12r, 3i, 1.5r, 0d99, ?a, ?\n, "é", "\x41", "\101", "\e".ord, "\s"] }
t { [123.to_s, -123.to_s, 123.to_s(2), 2**62, 2**63, -(2**63), 2**64 - 1, (2**64).class, 4611686018427387904 - 1, -4611686018427387905] }
t { [1.0, 1.5, 100.0, 1e100, 1.0e-10, -0.0, 3.14159265358979, 1/3.0, 2.0/3, 10.0/3, 1e15, 1e16, 123456789.0, 0.1 + 0.7] }
t { [Float::MAX.to_i.to_s.size, 255.chr, 97.chr, 0x1F600.chr("UTF-8"), 65.chr.encoding.to_s, 200.chr.encoding.to_s] }
