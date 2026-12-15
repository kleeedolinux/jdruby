# bundler resolver (rails new app, bundle install): Hash.new { |h, k| h[k] = Pkg.new(k, p, **opts) }
# then h["x"] must be the Pkg. jdruby: NoMethodError 'name' for String in resolver.rb:670.
# CRuby: Pkg / Pkg / Pkg / true
class Pkg
  attr_reader :name
  def initialize(name, plat, **o) = (@name = name; @o = o)
end
opts = { prerelease: false }
h = Hash.new { |hash, name| hash[name] = Pkg.new(name, [:ruby], **opts) }
p h["a"].class
h["b"] = Pkg.new("b", [:x], **opts.merge(dependency: 1))
p h["b"].class, h.fetch("a").class
deps = %w[a b c].inject({}) { |d, n| pk = h[n]; d[pk] = 1; d }
p deps.keys.all?(Pkg)
