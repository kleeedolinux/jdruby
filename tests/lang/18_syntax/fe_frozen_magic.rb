# frozen_string_literal: true
s = "lit"
p s.frozen?
p "a#{1}b".frozen?
p 'q'.frozen?
p "x".equal?("x")
begin
  s << "y"
rescue => e
  p e.class, e.message
end
p String.new("m").frozen?
p (+"lit").frozen?
p (-"lit").frozen?
p __FILE__.frozen?
