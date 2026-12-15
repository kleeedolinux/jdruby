# bundler definition.rb:783: SpecSet#find { |spec| ... } yields an Array under jdruby
require "rubygems"
require "bundler"
S = Struct.new(:name, :version, :dependencies, :platform)
set = Bundler::SpecSet.new([S.new("rack", "3", [], "ruby"), S.new("bundler", "4", [], "ruby")])
p set.class.ancestors.take(4)
set.each { |x| p x.class }
r = set.find { |spec| spec.name == "bundler" }
p r.class, r
module E; include Enumerable; end
class C; include Enumerable; def each(&b) = [1, 2].each(&b); end
p C.new.find { _1 == 2 }
# the actual bug: no match -> Enumerable#find must return nil, not each's return value
class C2; include Enumerable; def each(&b) = [1, 2].each(&b); end
p C2.new.find { _1 == 3 }
class C3; include Enumerable; def each(&b) = sorted.each(&b); def sorted = @s ||= [1, 2]; end
p C3.new.find { _1 == 3 }, C3.new.detect { _1 == 3 }
