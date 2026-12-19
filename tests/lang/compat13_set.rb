s = Set[1, 2, 3].compare_by_identity
p [s == Set[1, 2, 3], s.dup.compare_by_identity?, s.clone.compare_by_identity?]
p [(s & [1]), (s | [4]), (s ^ [2]), (s - [1])].map(&:compare_by_identity?)
p s.classify(&:odd?).values.map(&:compare_by_identity?)
p s.divide(&:odd?).map { |x| [x.to_a.sort, x.compare_by_identity?] }.sort
p Set[1, 2, 4, 5, 6, 10].divide { |x, y| (x - y).abs == 1 }.map { |x| x.to_a.sort }.sort
s.replace(Set[1, 2])
p s.compare_by_identity?
begin
  s.each { s << 3 }
rescue => error
  p [error.class, s.to_a.sort]
end
s.freeze
copy = s.clone(freeze: false)
copy << 3
p [s.to_a.sort, copy.to_a.sort]
cyclic = Set[]
cyclic << Set[cyclic]
p cyclic.inspect
class C13Each
  def each
    yield 1
    yield 2
  end
end
p Set.new(C13Each.new).to_a.sort
