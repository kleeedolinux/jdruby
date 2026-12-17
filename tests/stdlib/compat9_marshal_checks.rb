def t
  p yield
rescue => e
  puts "#{e.class}: #{e.message.sub(/0x\h+/, "X")}"
end
o = Object.new
class << o; @x = 1; end
t { Marshal.dump(o) }
o = Object.new
o.extend(Module.new)
t { Marshal.dump(o) }
t { Marshal.dump(Class.new(Range).new(1, 2)) }
module M9; end
o = Object.new.extend(M9)
t { Marshal.load(Marshal.dump(o)).singleton_class.include?(M9) }
t { Marshal.load(Marshal.dump(1..2)) }
t { Marshal.dump(Regexp.new("".b, Regexp::FIXEDENCODING)) }
