# cpx3: Oniguruma's match stack is no longer copied to the heap after a search
# (vendor/onig_sys regexec.c STACK_SAVE): searches that retry at many start positions,
# backtrack deeply (the stack grows past its first size) or run nested must be unchanged.
s = "ab" * 3000 + "c" + "x" * 50
p s =~ /c/, s =~ /(ab)+c/, s.match?(/\A(?:ab)*c/), s[/b(c)x+/, 1]
p s.scan(/ab/).size, s.gsub(/(a)(b)/) { "#{$2}#{$1}" }[0, 8], s.sub(/x+\z/, "!")[-3..]
p ("a" * 20_000 + "b") =~ /\A(?:a|ab)*b\z/, ("a" * 5000).match(/(a*)*$/)[0].size
p((1..300).map { |i| "k#{i}=v#{i}" }.join("&").scan(/(\w+)=(\w+)/).last)
deep = "(" * 15 + "x" + ")" * 15 # (deeper \g recursion: jdruby stops at Oniguruma's call nest limit, CRuby does not)
p deep =~ /\A(\((?:[^()]|\g<1>)*\))\z/, deep.match?(/\((?<in>x|\(\g<in>\))\)/)
p "  \t\n ".match?(/\A[[:space:]]*\z/), "".match?(/\A[[:space:]]*\z/), " a ".match?(/\A[[:space:]]*\z/)
r = "one two  three".gsub(/\w+/) { |w| w.gsub(/[aeiou]/) { |v| v.upcase.sub(/E/, "3") } }
p r, $~ && $~[0]
p "foo.bar/baz-1.2.3/lib/x.rb".sub(%r{\A(foo|qux)\.(\w+)/([^/]+)-([\w.]+)/(.*)}, '\2 (\3) \5')
t = (1..4).map { |k| Thread.new { (1..2000).count { |i| "line #{i} of #{k}".match?(/\A\w+ (\d+) of #{k}\z/) } } }
p t.map(&:value)
# encoding checks before a match (enc_match_check decides in a new order): cases that agree with CRuby
[[/b/, "abc"], [/b/, "héllo"], [/b/, "abc".b], [/é/, "héllo"], [/é/, "abc".b], [/b/u, "abc".encode("EUC-JP")], [/[[:alpha:]]+/, "ÿþabc".b]].each do |r, s|
  p [r.match?(s), s =~ r, s.sub(r, "_").bytesize]
end
[[/b/, "abc".encode("UTF-16LE")], [/é/, "abc".encode("UTF-16LE")]].each do |r, s|
  begin
    r.match?(s)
  rescue => e
    puts "#{e.class}: #{e.message}"
  end
end
p ("x" * 100_000).match?(/y/),("x" * 100_000 + "y").index(/y/), "héllo wörld".scan(/\p{L}+/)
