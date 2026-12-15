# bundler definition.rb:783 (`undefined method 'version' for Array`): SpecSet#sorted is
# TSort#tsort = Gem::TSort.tsort_each(method(:tsort_each_node), ...).to_a, an Enumerator
# made by to_enum(__method__, ...) over yields of `component.first`. Reference: [:a, :b].
require "tsort"
class G
  include TSort
  def initialize(h) = @h = h
  def tsort_each_node(&b) = @h.keys.sort.each(&b)
  def tsort_each_child(n, &b) = @h[n].each(&b)
end
p G.new({ b: [:a], a: [] }).tsort
p TSort.tsort_each(->(&b) { [1, 2].each(&b) }, ->(n, &b) { [].each(&b) }).to_a
def yields_first = (return to_enum(__method__) unless block_given?; [[1], [2]].each { |c| yield c.first })
p yields_first.to_a
