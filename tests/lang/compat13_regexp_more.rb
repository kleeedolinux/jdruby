p [/\y/.match("y").to_a, /\\y/.match("\\y").to_a]
p "abc".scan(Regexp.new("(?~abc)"))
p "xdef".scan(Regexp.new("(?~abc)"))
p (Regexp.new("(?<x>foo)(?(x)yes|no)") rescue $!.class)
p /(?<x>foo)(?(<x>)yes|no)/.match("fooyes").to_a
["^", "$", "\\A", "\\Z", "\\z", "\\G", "\\b", "\\B", "(?=c)", "(?!b)", "(?<=c)", "(?<!a)"].each do |assertion|
  p Regexp.new("a#{assertion}?b").match("ab").to_a
end
p /(?=(a))?/.match("a").to_a
p /(?:(?=a)|a)*/.match("aaa").to_a
v = $VERBOSE
begin
  $VERBOSE = nil
  p Regexp.new("foo(A{0,1}+)Abar").match("fooAAAbar").to_a
ensure
  $VERBOSE = v
end
old_timeout = Regexp.timeout
begin
  Regexp.timeout = 2.0
  local = Regexp.new("abc", timeout: 0.25)
  p [Regexp.timeout, /abc/.timeout, local.timeout, local.match?("Abc"), local === "abc"]
  p (Regexp.new("abc", timeout: -1).timeout rescue $!.class)
ensure
  Regexp.timeout = old_timeout
end

blank = Regexp.allocate
p [blank.inspect.start_with?("#<Regexp:0x"), blank.encoding, blank.fixed_encoding?, blank == blank, blank.match(nil)]
p [:to_s, :source, :options, :names, :named_captures, :hash, :timeout, :casefold?, :dup].map { |method|
  begin
    blank.public_send(method)
  rescue => e
    [e.class, e.message]
  end
}
p [(blank == Regexp.allocate rescue $!.class), (Regexp.new(blank) rescue $!.class), (Regexp.linear_time?(blank) rescue $!.class)]
p [(blank.match?("x") rescue $!.class), (Marshal.dump(blank) rescue $!.class)]
initialized = blank.send(:initialize, "test", true, timeout: 0.25)
p [initialized.equal?(blank), blank.source, blank.match?("TEST"), blank.timeout]
p [(blank.send(:initialize, "new") rescue $!.class), blank.dup.timeout, Regexp.new(blank).timeout]
class C13Prefix < Regexp
  def initialize(pattern, prefix: "a")
    super(prefix + pattern)
  end
end
p [C13Prefix.new("b", prefix: "c").source, C13Prefix.compile("d").source]
match = /a/.match("a")
p [(/a/.match rescue $!.class), (/a/.match? rescue $!.class), (match.[] rescue $!.class)]

# Regexp.new and compile accept at most two positional arguments in Ruby 4.
[[], ["abc", 0, "n"], ["abc", 0, nil], ["abc", 0, {timeout: 1}]].each do |args|
  [:new, :compile].each do |op|
    begin
      Regexp.public_send(op, *args)
      p :accepted
    rescue ArgumentError => err
      p [err.class, err.message]
    end
  end
end

# Preparing a /n regexp for a different subject encoding may warn. The
# callback can run Ruby before the native search starts, including a GC
# and another match using the same regexp.
previous = Regexp.timeout
verbose = $VERBOSE
class << Warning
  alias_method :c13_regexp_saved_warn, :warn
  def warn(message, **options)
    return c13_regexp_saved_warn(message, **options) unless message.include?("historical binary regexp")
    $c13_warnings += 1
    if $c13_subject
      $c13_nested = $c13_pattern.match("inner").to_a
      $c13_subject.replace("_" * 32 + "next")
      GC.start
    end
  end
end
begin
  $VERBOSE = false
  [nil, 1].each do |timeout|
    Regexp.timeout = timeout
    $c13_warnings = 0
    r = Regexp.new("([a-z]+)", Regexp::NOENCODING)
    p ["abc", "\u00e9abc", "\u00e9abc", "abc".b, "\u00e9abc"].map { |s| [r.match?(s), $c13_warnings] }
    [:match, :match?].each do |op|
      $c13_pattern = Regexp.new("([a-z]+)", Regexp::NOENCODING)
      $c13_warnings = 0
      $c13_subject = +"\u00e9old"
      first = $c13_pattern.public_send(op, $c13_subject)
      p [first && first.to_s, $c13_nested, $c13_subject.length, $c13_warnings]
      $c13_subject = +"\u00e9old"
      p [$c13_pattern.match?($c13_subject), $c13_subject.length, $c13_warnings]
      $c13_subject = nil
    end
  end
ensure
  $VERBOSE = verbose
  Regexp.timeout = previous
  class << Warning
    alias_method :warn, :c13_regexp_saved_warn
    remove_method :c13_regexp_saved_warn
  end
end
