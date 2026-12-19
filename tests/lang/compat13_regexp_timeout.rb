# A process-wide timeout affects literals too. Preserve captures across
# predicate searches, retries, nested matching and a collection.
previous = Regexp.timeout
begin
  Regexp.timeout = 1
  pair = /(?<name>[a-z]+)(?:=(?<value>\d+))?/
  saved = pair.match("key=42")
  p [/(a)\1/.match?("baa", 1), /(a)\1/.match?("baa", 2), $~.equal?(saved)]
  p "ñkey=42".match?(/(?<=ñ)key(?==)/, 1)
  p [/(a)(b)(c)(d)(e)(f)(g)(h)(i)/.match("abcdefghi").captures, pair.match("bare").to_a]
  p [pair.match("123"), Regexp.last_match, saved[:value]]
  p ["key=7".start_with?(pair), "key=7,other".rindex(pair, 6), $~.to_a]
  p "one=1,two,three=3".scan(pair)
  p pair.match("name=17") { |outer|
    inner = /(\d)(\d)/.match(outer[:value])
    GC.start
    [outer.to_a, inner.to_a, saved.to_a]
  }

  # This failed match needs more than one bounded attempt in Oniguruma.
  slow = /\A(a+)+\1\z/
  p slow.match?("a" * 16 + "!")
  subject = "a" * 28 + "!"
  local = Regexp.new(slow.source, timeout: 0.001)
  begin
    p local.match?(subject)
  rescue Regexp::TimeoutError => e
    p [e.class, e.message]
  end
  Regexp.timeout = 0.001
  begin
    p slow.match(subject)
  rescue Regexp::TimeoutError => e
    p [e.class, e.message]
  end
  Regexp.timeout = 1
  p [pair.match?("next"), pair.match("next").to_a, saved.to_a]
ensure
  Regexp.timeout = previous
end
