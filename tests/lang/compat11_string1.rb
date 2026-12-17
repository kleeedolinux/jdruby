# compat11: String.allocate encoding, force_encoding("internal"), unpack negative offset,
# append_features on a frozen module
p String.allocate.encoding, String.new.encoding, String.new("a").encoding
class SubS < String; end
p SubS.new.encoding, SubS.new("x").encoding
p "abc".dup.force_encoding("internal").encoding
p "abc".dup.force_encoding("external").encoding
begin
  "abc".unpack("C", offset: -1)
rescue ArgumentError => e
  p e.message
end
begin
  "abc".unpack1("C", offset: 9)
rescue ArgumentError => e
  p e.message
end
m = Module.new
c = Class.new.freeze
begin
  c.include(m)
rescue FrozenError => e
  p e.class
end
p c.ancestors.include?(m)
