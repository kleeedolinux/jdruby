# Thor/Rails commands (railties command/base.rb:146 `alias_method command_name, "perform"`)
# rely on method_added firing for alias_method/alias. CRuby: [:a, :b, :c, :d]
class C
  def self.method_added(m) = ($seen ||= []) << m
  def a; end
  alias_method :b, :a
  alias c a
  define_method(:d) {}
end
p $seen
