require "data"

def t(label)
  r = yield
  puts "#{label}: #{r.inspect}"
rescue Exception => e
  puts "#{label}: raised #{e.class}: #{e.message}"
end

class SubBox < CapiData::Box
  def extra = :sub
end

b = CapiData::Box.new(1, :two, "three")
GC.start
t("to_a") { b.to_a }
t("push") { 5.times { |i| b.push(i) }; GC.start; b.to_a }
t("incr") { [b.incr, b.incr] }
t("subclass") { s = SubBox.new(9); [s.class, s.to_a, s.extra, s.is_a?(CapiData::Box)] }
t("check") { CapiData.check(b) }
t("check wrong") { CapiData.check("str") }
t("check wrong data") { CapiData.check(CapiData.legacy("l")) }
t("kind") { CapiData.kind(b) }
t("kind sub type") { CapiData.kind(CapiData.sub_new) }
t("check sub type") { CapiData.check(CapiData.sub_new) }
t("kind str") { CapiData.kind("s") }
t("legacy") { l = CapiData.legacy("abc"); GC.start; CapiData.legacy_get(l) }
t("ivar on data") { b.instance_variable_set(:@x, 1); b.instance_variable_get(:@x) }
t("registered") { GC.start; CapiData.registered }
t("stress") { CapiData.stress(1000).first(4) }
t("guard") { CapiData.guard }
t("dup") { b.dup.class }
200.times { CapiData::Box.new("tmp") }
GC.start
GC.start
t("freed some") { CapiData.freed > 0 }
t("still alive") { b.to_a.size }
