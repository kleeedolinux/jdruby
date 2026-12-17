class C12R
  @iv = "str".dup
  @int = 1
  @fstr = "100".freeze
  def self.int = @int
  def self.str = @iv
  def self.fstr = @fstr
end
r = Ractor.new do
  out = []
  out << C12R.int << C12R.fstr
  begin
    C12R.str
  rescue Ractor::IsolationError => e
    out << e.message
  end
  begin
    C12R.instance_variable_get(:@iv)
  rescue Ractor::IsolationError => e
    out << e.class
  end
  out
end
p r.value
shared = Ractor.new {}
shared.instance_variable_set(:@iv, "str")
r = Ractor.new(shared) do |s|
  s.instance_variable_get(:@iv)
rescue Ractor::IsolationError => e
  e.message
end
p r.value
o = Object.new
o.instance_variable_set(:@a, 1)
Ractor.make_shareable(o.freeze)
p Ractor.new(o) { |x| x.instance_variable_get(:@a) }.value
pr1 = Proc.new { self }
pr2 = Ractor.shareable_proc(&pr1)
p [pr1.call == self, pr2.call.nil?, pr1.frozen?, pr2.frozen?]
pr3 = Ractor.shareable_proc(self: 5) { self + 1 }
p pr3.call
p C12R.str
