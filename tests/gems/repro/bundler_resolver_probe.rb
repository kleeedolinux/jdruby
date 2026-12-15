# Diagnostic preload (jdruby -r this bundle install): report String keys in the resolver's
# dependency hash (rails new demo: NoMethodError 'name' for String, resolver.rb:670).
require "bundler"
require "bundler/resolver"
Bundler::Resolver.prepend(Module.new do
  def to_dependency_hash(deps, packages)
    r = super
    bad = r.keys.reject { _1.respond_to?(:name) }
    unless bad.empty?
      warn "PROBE bad keys #{bad.inspect[0, 300]}"
      deps.each { |d| pk = packages[d.name]; warn "PROBE dep #{d.class} #{d.name.inspect} -> #{pk.class}" unless pk.respond_to?(:name) }
      warn "PROBE packages default_proc=#{packages.default_proc.inspect} cbi=#{packages.compare_by_identity?}"
    end
    r
  end
end)
