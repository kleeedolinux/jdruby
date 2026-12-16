# An alias of an inherited method is owned by the aliasing class (Method#owner), so
# rspec-mocks restores it after any_instance stubbing.
class G
  def gm = 1
end
class Pa < G
  alias pa gm
  def call_pa = pa
end
p Pa.instance_method(:pa).owner
p Pa.instance_method(:pa).name, Pa.instance_method(:pa).original_name
p Pa.new.method(:pa).owner
p Pa.instance_method(:gm).owner
Pa.class_exec do
  alias_method :__pa_stash, :pa
  define_method(:pa) { 2 }
end
p Pa.new.call_pa
own = Pa.instance_method(:__pa_stash).owner
Pa.class_exec do
  remove_method :pa
  alias_method :pa, :__pa_stash if own == self
  remove_method :__pa_stash
end
p Pa.new.call_pa
p own
