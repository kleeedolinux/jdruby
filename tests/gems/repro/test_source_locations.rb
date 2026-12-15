# Diagnostic: -r this before a Minitest file; reports results whose
# o.method(o.name).source_location is nil (Rails::TestUnitReporter#relative_path_for crashes).
require "minitest"
module NilSL
  def from(o)
    m = o.method(o.name)
    if m.source_location.nil?
      warn "NILSL #{o.class}##{o.name} owner=#{m.owner} sc=#{o.singleton_methods.inspect} um=#{o.class.instance_method(o.name).source_location.inspect}"
    end
    super
  end
end
Minitest::Result.singleton_class.prepend(NilSL)
