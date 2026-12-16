# copied to t/rel.rb and run as `jdruby t/rel.rb` by std14_lazy_lower_chdir.sh
class K
  def setup = Dir.chdir("sub")
  def later
    "ok"
  end
end
k = K.new
puts k.setup == 0 ? "ok" : "?"
puts k.later
puts K.new.later
