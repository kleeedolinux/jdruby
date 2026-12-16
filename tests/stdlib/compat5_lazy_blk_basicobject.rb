# A never-assigned &blk read inside a block of a BasicObject method (activesupport
# json/encoding_test People#each): JDRuby's lazy-&blk helper Kernel#__jd_outer_blk is not
# found on a BasicObject receiver (NoMethodError). CRuby prints [1, 2] / [1, 2].
C = Class.new(BasicObject) do
  def each(*, &blk)
    out = []
    [1, 2].each do |p|
      out << p if blk
    end
    out
  end
  def give(&blk) = [3].map { |x| blk ? blk.call(x) : x }
end
o = C.new
r = []
::Kernel.p(o.each { |x| r << x })
::Kernel.p(o.give { |x| x * 2 }, o.give)
