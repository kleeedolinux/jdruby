# compat7: Fiber#storage= / storage validation / Fiber[] keys; IO#puts and #print through a
# redefined #write.
f = Fiber.new(storage: {life: 42}) do
  Fiber.current.storage = {life: 43}
  a = Fiber.current.storage
  Fiber.current.storage = nil
  Fiber[:x] = 10
  Fiber["y"] = 1
  Fiber[:y] = nil
  [a, Fiber.current.storage, Fiber["x"]]
end
p f.resume
[42, {life: 1}.freeze, {1 => 2}].each do |st|
  begin
    Fiber.new(storage: st) {}
  rescue => e
    p [e.class, e.message]
  end
  begin
    Fiber.current.storage = st
  rescue => e
    p [e.class, e.message]
  end
end
[Object.new, 12].each { |k| begin; Fiber[k]; rescue TypeError => e; p e.message.sub(/0x\h+/, ""); end }
g = Fiber.new(storage: {a: 1}) { 1 }
begin
  g.storage
rescue ArgumentError => e
  p e.message
end

r, w = IO.pipe
out = +""
w.define_singleton_method(:write) { |*s| out << s.join; s.join.bytesize }
w.puts
w.puts(nil, nil, [1, [2]], "x\n")
w.print("a", "b")
p out
out.clear
x = [2]
x << x
w.puts(x)
w.puts([])
p out
w.close; r.close
Fiber[:t] = 5
p Thread.new { Fiber[:t] }.value
y = [1, [2]]
y[1] << y
puts y
