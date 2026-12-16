# cpx: instructions per operation (perf stat -e instructions:u, load independent).
#   ruby bench/cpx_calls.rb <mode> <n>
# The loop body runs inside a method (so it is JIT-compiled), "base" is the empty loop.
class K
  attr_reader :a
  attr_accessor :b
  def initialize; @a = 1; @b = 2; @h = { x: 1, "s" => 2 }; @s = "hello world"; @arr = [1, 2, 3]; end
  def m0; 1; end
  def m1(x); x; end
  def m3(x, y, z); x; end
  def opt(x, y = 2); x; end
  def kw(x, k: 1); x; end
  def kw2(x, k: 1, j: 2); x; end
  def rest(*a); 1; end
  def blk; yield 1; end
  def blk2(&b); b.call(1); end
  def iv; @a; end
  def self.cm(x); x; end
end
class K2 < K
  def m1(x); super; end
  def m3(x, y, z); super(x, y, z); end
end

def run(mode, n)
  k = K.new; k2 = K2.new; h = { x: 1, "s" => 2 }; s = "hello world"; arr = [1, 2, 3]; sym = :x
  str = "abc"; i = 0; t = 0
  case mode
  when "base" then while i < n; i += 1; end
  when "m0" then while i < n; k.m0; i += 1; end
  when "m1" then while i < n; k.m1(i); i += 1; end
  when "m3" then while i < n; k.m3(i, i, i); i += 1; end
  when "opt" then while i < n; k.opt(i); i += 1; end
  when "kw" then while i < n; k.kw(i, k: 2); i += 1; end
  when "kw0" then while i < n; k.kw(i); i += 1; end
  when "kw2" then while i < n; k.kw2(i, k: 2, j: 3); i += 1; end
  when "rest" then while i < n; k.rest(i, i); i += 1; end
  when "blk" then while i < n; k.blk { |x| x }; i += 1; end
  when "blk2" then while i < n; k.blk2 { |x| x }; i += 1; end
  when "iv" then while i < n; k.iv; i += 1; end
  when "attr" then while i < n; k.a; i += 1; end
  when "attrw" then while i < n; k.b = i; i += 1; end
  when "cm" then while i < n; K.cm(i); i += 1; end
  when "super1" then while i < n; k2.m1(i); i += 1; end
  when "super3" then while i < n; k2.m3(i, i, i); i += 1; end
  when "new" then while i < n; K.allocate; i += 1; end
  when "hget" then while i < n; h[sym]; i += 1; end
  when "hgets" then while i < n; h["s"]; i += 1; end
  when "hset" then while i < n; h[sym] = i; i += 1; end
  when "hfetch" then while i < n; h.fetch(sym); i += 1; end
  when "aget" then while i < n; arr[1]; i += 1; end
  when "asize" then while i < n; arr.size; i += 1; end
  when "afirst" then while i < n; arr.first; i += 1; end
  when "ssize" then while i < n; s.size; i += 1; end
  when "sfrozen" then while i < n; s.frozen?; i += 1; end
  when "seq" then while i < n; s == str; i += 1; end
  when "sdup" then while i < n; s.dup; i += 1; end
  when "sinterp" then while i < n; "a#{s}b"; i += 1; end
  when "sconcat" then while i < n; t = +"a"; t << s; i += 1; end
  when "symtos" then while i < n; sym.to_s; i += 1; end
  when "isa" then while i < n; k.is_a?(K); i += 1; end
  when "resp" then while i < n; k.respond_to?(:m0); i += 1; end
  when "nil" then while i < n; k.nil?; i += 1; end
  when "send" then while i < n; k.send(:m1, i); i += 1; end
  when "psend" then while i < n; k.public_send(:m1, i); i += 1; end
  when "each" then while i < n; arr.each { |x| x }; i += 1; end
  when "map" then while i < n; arr.map { |x| x }; i += 1; end
  when "heach" then while i < n; h.each { |a, b| a }; i += 1; end
  when "ary" then while i < n; [i, i]; i += 1; end
  when "hash" then while i < n; { a: i }; i += 1; end
  when "splat" then while i < n; k.m3(*arr); i += 1; end
  when "match" then while i < n; s.match?(/wor/); i += 1; end
  when "start" then while i < n; s.start_with?("he"); i += 1; end
  when "time" then while i < n; Time.now; i += 1; end
  else raise "mode?"
  end
end
mode = ARGV[0]; n = (ARGV[1] || 2_000_000).to_i
run(mode, 20_000)
run(mode, 20_000)
run(mode, n)
