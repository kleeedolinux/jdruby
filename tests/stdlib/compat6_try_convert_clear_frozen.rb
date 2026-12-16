# frozen_string_literal: true
# String.try_convert / String#clear on frozen literals (puma NullIO#read).
p String.try_convert(Object.new)
p String.try_convert("a")
b = ""
p b.frozen?
begin
  b.clear
  p :no_raise
rescue => e
  p e.class
end
begin
  "".freeze.clear
  p :no_raise
rescue => e
  p e.class
end
def m(buffer = nil)
  buffer = if buffer.nil?
    "".b
  else
    String.try_convert(buffer) or raise TypeError, "no implicit conversion of #{buffer.class} into String"
  end
  buffer.clear
  buffer
end
[Object.new, "".freeze, nil].each do |x|
  p m(x)
rescue => e
  p e.class
end
