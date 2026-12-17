# compat10: Kernel#=~ no longer exists (Ruby 3.2+); !~ calls #=~ and raises without it
p Object.new.respond_to?(:=~), nil =~ /a/, :ab =~ /b/, "ab" !~ /z/
begin
  Object.new !~ 1
rescue NoMethodError => e
  p e.class
end
o = Object.new.freeze
begin
  o.define_singleton_method(:foo) { 1 }
rescue FrozenError => e
  p e.class
end
p SystemExit.new.message, SystemExit.new(3).message, SystemExit.new(2, "m").message
begin
  exit 4
rescue SystemExit => e
  p [e.message, e.status]
end
nm = "bad_ivar"
o = Object.new
begin
  o.instance_variable_get(nm)
rescue NameError => e
  p e.name.equal?(nm), e.receiver.equal?(o)
end
begin
  Object.class_variable_get("bad_cvar")
rescue NameError => e
  p e.name, e.receiver
end
# then / yield_self without a block: a sized Enumerator
p 5.then.size, 5.yield_self.size, 5.then.each { |x| x + 1 }
begin
  system("true", exception: :x)
rescue ArgumentError => e
  p e.message
end
