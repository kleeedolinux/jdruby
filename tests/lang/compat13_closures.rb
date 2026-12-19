class C13Lambda
  def lambda(&block) = block
  def ret
    lambda { return 1 }.call
    2
  end
  def acts_like_proc
    lambda { |a, b| [a, b] }.call([1, 2])
  end
end
p [C13Lambda.new.ret, C13Lambda.new.acts_like_proc]
literal = lambda { |a| a }
p [literal.lambda?, (literal.call rescue $!.class), literal.call(:ok)]
p [lambda(&literal).equal?(literal), (lambda(&proc{}) rescue $!.class)]
p [proc { |x| }.parameters(lambda: nil), literal.parameters(lambda: nil)]
p (literal.curry.binding rescue $!.class)
def c13_plain_proc
  proc { 1 }
end
one, two = c13_plain_proc, c13_plain_proc
p [one == two, one == one.dup, one == one.clone]
p [(..nil), (..."abc"), ([]...), (1.0..3), ("a".."d")].map { |r| r.size rescue $!.class }
