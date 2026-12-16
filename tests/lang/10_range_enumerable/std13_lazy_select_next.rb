# Enumerator::Lazy#next after lazy.select (capybara Result#each)
e = [1, 2, 3, 4].lazy.select(&:even?)
p e.next
p e.next
begin
  e.next
rescue StopIteration
  p :stop
end
e2 = [1, 2].each_slice(1).lazy.map { |x| x }
p e2.next
p (1..Float::INFINITY).lazy.map { |x| x * 2 }.select { |x| x % 3 == 0 }.first(2)
l = [3, 4].lazy
p l.next
p [3, 4].lazy.filter_map { |x| x * 2 if x > 3 }.next
p l.next
p [5].to_enum.lazy.next
