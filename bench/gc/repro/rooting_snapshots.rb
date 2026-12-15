# Rooting audit (rt11): builtins that keep Values only in a Rust Vec while
# Ruby code (yield / each / <=>) allocates. Run with
#   JDRUBY_GC_STRESS=1 JDRUBY_GC_CHECK=1 jdruby bench/gc/repro/rooting_snapshots.rb
# Expected output = CRuby's.
class E
  include Enumerable
  def initialize(n) = @n = n
  def each
    @n.times { |i| yield "s#{i}" + ("x" * (i % 7)) }
    self
  end
end

# each_cons window (enumerable.rs: win Vec)
r = []
E.new(30).each_cons(3) { |a| r << a.map(&:size).sum }
p r.sum
p E.new(12).each_cons(4).to_a.map { |a| a.join(",") }.last

# each_slice / min_by / sort_by / group_by / chunk_while / zip / to_a
p E.new(25).each_slice(4).map { |a| a.join.size }
p E.new(40).min_by(3) { |s| [s.size, s] }
p E.new(40).sort_by { |s| [-s.size, s] }.first(3)
p E.new(30).group_by(&:size).transform_values(&:size).sort
p E.new(30).chunk_while { |a, b| a.size <= b.size }.map(&:size)
p E.new(10).zip(E.new(10)).map { |a, b| a + b }.last
p E.new(20).each_entry.to_a.last
p E.new(20).partition { |s| s.size.odd? }.map(&:size)
p E.new(20).minmax_by(&:size)
p E.new(20).tally_by(&:size).sort rescue p E.new(20).map(&:size).tally.sort
p E.new(30).uniq(&:size)
p E.new(30).sum("")[0, 20]
p E.new(30).inject { |a, b| a.size > b.size ? a : b }
p E.new(30).sort.first(2)
p E.new(30).max(2)
p E.new(30).each_with_object([]) { |s, acc| acc << s.upcase }.last
p E.new(30).flat_map { |s| [s, s.reverse] }.last(2)
p E.new(30).filter_map { |s| s * 2 if s.size > 5 }.size
p E.new(30).to_set.size rescue p :noset

# Array snapshots mutated by the block
a = (1..30).map { |i| "a#{i}" * 2 }
p a.each_with_index.map { |s, i| a.clear if i == 5; s + "!" }.size
b = (1..30).map { |i| "b#{i}" }
p b.sort_by { |s| x = "t" * 50; s.size }.size
c = (1..20).map { |i| "c#{i}" }
p c.map { |s| c.replace([]) if s == "c3"; s.size }.sum
h = (1..30).to_h { |i| ["k#{i}", "v#{i}" * 3] }
p h.map { |k, v| h.clear if k == "k4"; k + v }.size
h2 = (1..30).to_h { |i| ["k#{i}", "v#{i}"] }
p h2.transform_keys { |k| h2.delete("k9"); k + "!" }.size
p h2.select { |k, v| "z" * 40; true }.size
p [3, 1, 2].map { |i| "q" * i }.sort { |x, y| "w" * 30; x.size <=> y.size }
p (1..40).map { |i| "m#{i}" }.permutation(2).first(2)
p (1..6).map { |i| "p#{i}" }.combination(3).map(&:join).last
p (1..6).map { |i| "x#{i}" }.product((1..3).map { |i| "y#{i}" }).last
p (1..20).map { |i| "w#{i}" }.each_slice(3).map(&:join).last
