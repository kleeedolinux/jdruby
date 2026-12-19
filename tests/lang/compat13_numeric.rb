p Numeric.instance_method(:magnitude) == Numeric.instance_method(:abs)
p Enumerator.instance_method(:with_object) == Enumerator.instance_method(:each_with_object)
p Float::NAN.polar.map(&:nan?)
p [-0.0.polar, 0.0.polar]

class C13Number < Numeric
  def /(n) = 42.5
end
number = C13Number.new
[0, 0.0, 0r, Complex(0, 0), Complex(0, 1)].each do |denominator|
  p (number.div(denominator) rescue $!.class)
end
[number, 1, 1.5, 1 << 80].each do |n|
  begin
    def n.local_method = :called
  rescue TypeError => e
    p [n.class, e.class, n.respond_to?(:local_method)]
  end
end
