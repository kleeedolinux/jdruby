def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { [format("%x", -255), format("%o", -8), format("%b", -5), format("%#x", -255), format("%+x", -255), format("%08x", -1), format("%.6x", -1), format("%X", -255)] }
t { [format("%5s|%-5s|", "ab", "cd"), format("%05d", -42), format("%+.3e", 12345.678), format("%.0e", 5.5), format("%#.0f", 3.0), format("%g", 100000.0), format("%g", 1000000.0), format("%.3g", 3.14159)] }
t { [format("%c%c", 72, "i"), format("%%d"), format("%-+5d|", 3), format("% 05d", 7), format("%.2s", "xyz"), format("%3$s %1$s %2$s", "a", "b", "c")] }
t { [format("%s", [1, "a"]), format("%p", nil), format("%d", 2**70), format("%x", 2**70), format("%e", 0.0), format("%f", -0.0), format("%.10f", 1.0 / 3)] }
t { format("%d", "abc") }
t { format("%d %d", 1) }
t { [format("%<n>d-%<m>s", n: 1, m: "x"), format("%{a}%{b}", a: 1, b: 2), format("%08.2f", -1.5), format("%+08.2f", 1.5), format("%a", 1.0)] }
t { format("%{missing}", {}) }
t { ["%s=%d" % ["k", 5], "%.1f%%" % 99.5, "%-3s|" % :ab, "%05.1f" % 2.25, "%d items" % 3.9] }
