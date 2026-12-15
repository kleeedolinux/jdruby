# Shape of Bundler::Resolver#initialize's @cached_dependencies (resolver.rb:72):
# a Hash whose default proc stores a Hash whose default proc reads the outer
# block's parameter (`package`) much later, from a reject block.
Pkg = Struct.new(:name)
Dep = Struct.new(:name, :req)
Ver = Struct.new(:num, :deps) do
  def dependencies = deps
end
class Res
  def initialize
    @incompat = Hash.new { |h, k| h[k] = {} }
    @packages = Hash.new { |h, k| h[k] = Pkg.new(k) }
    @cached = Hash.new do |dependencies, package|
      dependencies[package] = Hash.new do |versions, version|
        versions[version] = to_hash(version.dependencies.reject { |d| d.name == package.name }, @packages)
      end
    end
  end
  def to_hash(deps, packages)
    deps.each_with_object({}) { |d, h| h[packages[d.name]] = d.req }
  end
  def deps_for(pkg, ver) = @cached[pkg][ver]
end
r = Res.new
names = (0...60).map { |i| "gem#{i}" }
pkgs = names.map { |n| Pkg.new(n.dup) }
vers = pkgs.map { |p| (0...6).map { |v| Ver.new("#{v}.0", (0...5).map { |j| Dep.new(names[(p.name.size * 7 + v + j * 3) % 60].dup, ">= #{j}") }) } }
sum = 0
40.times do |round|
  pkgs.each_with_index do |p, i|
    vers[i].each do |v|
      h = r.deps_for(p, v)
      h.each_key { |k| raise "bad key #{k.inspect}" unless k.is_a?(Pkg) }
      sum += h.size
    end
  end
  # churn
  junk = Array.new(200) { |k| ["x#{k}", { k => "v" * (k % 9) }] }
  r = Res.new if round % 10 == 9
end
p sum
