class Al
  def orig = :orig
  alias copy orig
  alias_method :copy2, :orig
  alias :"sym copy" orig
  def orig = :new_orig
  def gone = 1
  undef gone
  def g2 = 2
  def g3 = 3
  undef :g2, g3
  def name_of = __method__
  alias aliased_name name_of
end
a = Al.new
p a.copy, a.copy2, a.send(:"sym copy"), a.orig, a.respond_to?(:gone), a.respond_to?(:g2), a.respond_to?(:g3)
p a.name_of, a.aliased_name
begin
  a.gone
rescue NoMethodError => e
  p e.message
end
$old = 1
alias $new $old
$new = 7
p $old
class Sub < Al
  undef_method :copy
  remove_method :orig rescue p $!.class
end
p Sub.new.respond_to?(:copy), Sub.new.orig
class String
  alias old_up upcase
  def shout = old_up + "!"
end
p "hi".shout
module Mz
  def self.x = :x
  class << self
    alias y x
  end
end
p Mz.y
p Al.instance_method(:copy).name, Al.instance_method(:copy).original_name
p Al.public_method_defined?(:copy), Al.method_defined?(:gone)
