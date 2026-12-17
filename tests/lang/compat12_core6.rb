class C12P < Proc; end
pr = C12P.new { "hello".size }
q = C12P.new(&pr)
p [pr.class, q.equal?(pr), q.call]
m = "hello".method(:size)
pm = C12P.new(&m)
p [pm.class, C12P.new(&pm).equal?(pm), pm.call]
ps = C12P.new(&:size)
p [ps.class, C12P.new(&ps).equal?(ps), ps.call("abc")]
x = proc { 1 }
p [Proc.new(&x).equal?(x), C12P.new(&x).equal?(x), C12P.new(&x).class]
%w[UTF-16BE UTF-16LE UTF-32BE UTF-32LE].each do |e|
  p [e, "é".encode(e).to_sym.inspect, "aé".encode(e).to_sym.inspect]
end
