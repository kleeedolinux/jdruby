def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
t { ["a b  c".split, "a,b,,".split(","), "a,b,,".split(",", -1), "a,b,c".split(",", 2), "abc".split(""), "a1b2c".split(/\d/), "a1b2c".split(/(\d)/)] }
t { ["  lead".split(" "), "x".split(","), "".split(","), "a  b".split(" ", -1), "a\tb\nc".split, "a|b".split("|"), "aXbXc".split("X", -1)] }
t { ["a\nb\r\nc\n".lines, "a\nb".lines(chomp: true), "a--b--c".split("--"), "abc".each_char.to_a.join("/"), "CSV,line,here".split(",").map(&:downcase)] }
t { ["hello world".partition(" "), "hello".partition("x"), "a.b.c".rpartition("."), "key=val=x".split("=", 2), "2024-01-02".split("-").map(&:to_i)] }
t { ["%w[a b]", %w[a b c], %W[#{1 + 1} x], %i[p q], "a b".split.map(&:to_sym), ["x", "y"].join(", "), [1, 2].join] }
t { ["abc".start_with?(""), "".empty?, " ".empty?, "a".ord, "abc".slice(1..), "hello"[-3, 2], "hello".chars.each_slice(2).map(&:join)] }
