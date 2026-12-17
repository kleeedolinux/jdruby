o = Object.new
def o.each
  yield
  yield nil
  yield 1
  yield 1, 2
  yield [1, 2]
  yield [1, 2], 3
end
e = o.to_enum
6.times { p e.next_values }
e.rewind
6.times { p e.peek_values; p e.next_values }
e.rewind
6.times { p e.peek; p e.next_values }
e.rewind
6.times { p e.peek_values; p e.next }
p [1, 2].each.next_values
p [[1, 2]].each.peek_values
p({a: 1}.each.next_values)
p (1..3).lazy.map { |x| x * 2 }.next_values
begin
  e.next_values
  e.next_values
rescue StopIteration => x
  p x.class
end
