# Kernel#Hash TypeError text (object.c rb_Hash)
p Hash(nil), Hash([]), Hash({a: 1}), Hash([[1, 2]].to_h)
[1, "foo", [1], :s, Object.new].each do |v|
  begin
    Hash(v)
  rescue TypeError => e
    p e.message.sub(/#<Object:0x\h+>/, "obj")
  end
end
