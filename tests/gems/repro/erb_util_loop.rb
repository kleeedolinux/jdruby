# activesupport core_ext/erb/util.rb + a class including ERB::Util (ActionView::Base does):
# html_escape -> unwrapped_html_escape -> super must reach ERB::Escape#html_escape.
# CRuby: "&lt;" "&lt;" ; jdruby: SystemStackError (super loops back into ERBUtil#html_escape).
require "active_support"
require "active_support/core_ext/string/output_safety"
class X
  include ERB::Util
  def go = html_escape("<")
end
p ERB::Util.html_escape("<")
m = X.new.method(:unwrapped_html_escape)
p [m.owner, m.original_name, m.super_method&.owner]
p X.new.go
