# faraday options.rb: `class Options < Struct` then `Faraday::Options.new(:name, :instrumenter)
# do ... end` (request/instrumentation.rb:8) -> jdruby "struct size differs".
# CRuby: [[:name, :instrumenter], "n", true]
class Opt < Struct
  def self.from(h) = new(*members.map { h[_1] })
end
O2 = Opt.new(:name, :instrumenter) do
  def name = self[:name] || "dflt"
end
o = O2.from(name: "n")
p [O2.members, o.name, O2.ancestors.include?(Opt)]
