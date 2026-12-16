# enum_for(:m, **kw) must re-call m with keyword arguments (activerecord batches_test 2 E:
# Post.find_each(batch_size: 100000).with_index -> ArgumentError given 1, expected 0).
# CRuby 4.0: [[1, 0], [2, 1]] twice
class C
  def each_b(batch_size: 1)
    return enum_for(:each_b, batch_size: batch_size) { 2 } unless block_given?
    yield 1
    yield 2
  end
end
p C.new.each_b(batch_size: 5).with_index.to_a
p C.new.each_b(batch_size: 5).each_with_index.to_a
