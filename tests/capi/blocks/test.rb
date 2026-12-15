require "blocks"

def t(label)
  r = yield
  puts "#{label}: #{r.inspect}"
rescue Exception => e
  puts "#{label}: raised #{e.class}: #{e.message}"
end

t("yield_values |a, b|") { CapiBlocks.yield_values { |a, b| [a, b] } }
t("yield_values |*a|") { CapiBlocks.yield_values { |*a| a } }
t("yield_values |a|") { CapiBlocks.yield_values { |a| a } }
t("yield_values lambda") { CapiBlocks.yield_values(&->(*a) { a.size }) }
t("given") { [CapiBlocks.given, CapiBlocks.given {}] }
t("block_proc") { CapiBlocks.block_proc { |x, y| [x, y] } }
t("block_proc none") { CapiBlocks.block_proc }
t("map") { CapiBlocks.map([1, 2, 3], 10) }
t("each_pair") { CapiBlocks.each_pair({ a: 1, b: 2 }) }
t("proc_new") { pr = CapiBlocks.proc_new(5); [pr.call(1), [1, 2].map(&pr), pr.lambda?] }
t("lambda_info") { CapiBlocks.lambda_info(-> {}) }
t("lambda_info proc") { CapiBlocks.lambda_info(proc {}) }
t("pass_block") { CapiBlocks.pass_block([1, 2, 3, 4]) { |x| x.even? } }
t("with_block") { CapiBlocks.with_block([1, 2], proc { |x| x + 100 }) }
t("enum") { c = CapiBlocks::Coll.new; [c.map { |x| x * 2 }, c.to_a, c.each.next, c.include?(2), c.sort.reverse] }
t("need") { CapiBlocks.need }
t("need ok") { CapiBlocks.need {} }
t("yield no block") { CapiBlocks.yield_noblock }
t("kw_given") { [CapiBlocks.kw_given(a: 1), CapiBlocks.kw_given({ a: 1 }), CapiBlocks.kw_given(1)] }
o = Object.new
def o.kwm(k:) = [:kw, k]
t("call_kw") { CapiBlocks.call_kw(o) }
t("iterate_each") { r = []; CapiBlocks.iterate_each([7, 8]) { |x| r << x }; r }
