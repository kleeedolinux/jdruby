# activesupport core_ext/erb/util.rb: `private :m` in a module that includes the defining
# module makes a private copy; `super` inside the copied body must still resolve from the
# module that DEFINED the body (CRuby: [:base, "x"] twice), jdruby loops (SystemStackError).
module U
  def esc(s) = [:base, s]
  module_function :esc
end
module Ext
  def esc(s) = super(s)
  alias raw_esc esc
  def esc(s) = raw_esc(s)
end
module Priv
  include Ext
  private :raw_esc, :esc
end
module U
  prepend Priv
  singleton_class.prepend Ext
end
class V
  include U
  def go = esc("x")
end
p V.new.go
p U.esc("x")
