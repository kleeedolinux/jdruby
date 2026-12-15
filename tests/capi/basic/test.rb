require "basic"

def t(label)
  r = yield
  puts "#{label}: #{r.inspect}"
rescue Exception => e
  puts "#{label}: raised #{e.class}: #{e.message}"
end

Pt = Struct.new(:a)
o = CapiBasic::Thing.new
t("zero") { o.zero }
t("one") { o.one(5).size }
t("three") { o.three(1, :b, "c") }
t("fifteen") { o.fifteen(*(1..15).to_a) }
t("var") { o.var(1, 2, 3) }
t("var0") { o.var }
t("ary") { o.ary(1, 2) }
t("arity3 wrong") { o.three(1) }
t("arity -1 method arity") { o.method(:var).arity }
t("arity 3 method arity") { o.method(:three).arity }
t("scan1") { CapiBasic::Thing.scan(1) }
t("scan2") { CapiBasic::Thing.scan(1, 2) }
t("scan3") { CapiBasic::Thing.scan(1, 2, 3, 4, 5) { } }
t("scan kw") { CapiBasic::Thing.scan(1, 2, k: 1) }
t("scan arity") { CapiBasic::Thing.scan }
t("kw") { CapiBasic.kw(req: 1, opt: 2) }
t("kw2") { CapiBasic.kw(req: 1) }
t("kw missing") { CapiBasic.kw(opt: 1) }
t("kw unknown") { CapiBasic.kw(req: 1, bad: 2) }
[1, "s", :sym, nil, true, false, 1.5, 2**70, [1], {a: 1}, Object.new, Object, Kernel, 1r, Pt.new(1)].each do |v|
  t("types #{v.class}") { CapiBasic.types(v) }
end
t("strings") { CapiBasic.strings("XY") }
t("strval") { CapiBasic.strval("plain") }
t("strval err") { CapiBasic.strval(5) }
t("strval nul") { CapiBasic.strval("a\0b") }
t("arrays") { CapiBasic.arrays([1, 2, 3]) }
t("hashes") { CapiBasic.hashes({x: 1, stop: 2, y: 3}) }
t("nums") { CapiBasic.nums(2**63 + 5) }
t("nums err") { CapiBasic.nums(2**64 + 5) }
t("nums neg") { CapiBasic.nums(-3) }
t("num2int") { CapiBasic.num2int(2**40) }
t("num2int float") { CapiBasic.num2int(3.7) }
t("num2int nil") { CapiBasic.num2int(nil) }
t("num2long big") { CapiBasic.num2long(2**64) }
t("num2long str") { CapiBasic.num2long("1") }
t("syms") { CapiBasic.syms(:abc) }
t("call") { CapiBasic.call(5) }
t("const") { CapiBasic::VERSION }
t("private") { o.secret }
t("alias") { o.nothing }
t("attr") { o.attr = 5; o.attr }
t("respond") { [o.respond_to?(:zero), o.respond_to?(:secret)] }
t("instance_methods") { CapiBasic::Thing.instance_methods(false).sort }
