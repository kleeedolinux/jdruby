# spec5 round 11: split / chomp / oct / sub \+ / bsearch / step (compare with the reference)
p " now's  the time  ".split(" ", -1), "hi!".split("", -1), "hi".split("", 5), "   ".split(" ", -1), "1,2,".split(",", 3), "a,b".split(",", 0)
p "a b ".split(" ", 2), "".split(",", -1), "abc".split("", 2)
p "abc\r\r".chomp("\n"), "abc\r\n".chomp("\n"), "abc\r".chomp, "ab\n\n".chomp("")
p "500".oct, "0d500".oct, "_7".oct, "7__3".oct, "+0b1010".oct, "-0x1f".oct, "0o17".oct, "1_7".oct
p "hello".sub(/(l)(l)?/, '<\+>'), "hello".gsub(/(h)|(e)/, '[\+]')
p (0..100).bsearch { |x| x >= 37 }, (0.0..10.0).bsearch { |x| x >= 2.5 }, (-1.0...0.0).bsearch { |x| x >= -0.5 }
p (1..).bsearch { |x| x >= 1000 }, (..10).bsearch { |x| x >= -1000 }, (0...(2**70)).bsearch { |x| x >= 2**65 }
p 1.0.step(2.0, 0.5).size, 1.step(10, 3).size, 11.0.step(10, 1).size, 1.step(to: Float::INFINITY, by: Float::INFINITY).size
begin; 1.step(5, to: 3) {}; rescue ArgumentError => e; p e.message; end
begin; ("a".."b").bsearch; rescue TypeError => e; p e.message; end
