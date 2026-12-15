def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { ["abc".center(9), "abc".center(9, "*"), "abc".ljust(6, "."), "abc".rjust(6, "12"), "abc".center(2)] }
t { ["  hi  ".strip, "  hi  ".lstrip, "  hi  ".rstrip, "\t\nhi\n".strip, "xxhixx".delete_prefix("xx").delete_suffix("xx")] }
t { ["hello\n".chomp, "hello\r\n".chomp, "hello".chomp("lo"), "hello".chop, "a\n\n".chomp, "abc".chomp("")] }
t { ["abc" * 3, "a" + "b", "abc" <=> "abd", "a" == "a", "abc".eql?("abc"), "abc".equal?("abc")] }
t { ["%05d" % 42, "%-5s|" % "ab", "%x" % 255, "%o" % 8, "%b" % 5, "%e" % 12345.678, "%.3f" % 3.14159, "%+d" % 5] }
t { ["%s and %s" % ["a", "b"], "%<a>s-%<b>d" % {a: "x", b: 3}, "%{a}" % {a: 1}, "%c" % 65, "%%"  % [], "%10.4f|" % Math::PI] }
t { [format("%08.3f", 3.14159), format("%-8d|", 42), format("% d", 42), format("%#x", 255), format("%#o", 8), format("%X", 255)] }
t { [format("%.2e", 0.000123), format("%g", 1234567.0), format("%g", 0.0001234), format("%s", nil), format("%p", [1]), format("%5.1s|", "abc")] }
t { ["abc".succ, "az".succ, "zz".succ, "a9".succ, "Zz".succ, "1.9".succ, "".succ] }
t { ["abc".reverse, "abc".ord, 97.chr, "abc".sum, "ab".hash == "ab".hash] }
