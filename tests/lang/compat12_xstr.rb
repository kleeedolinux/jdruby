class C12X
  def `(cmd) = [cmd, cmd.frozen?]
  def run1 = `echo 1`
  def run2 = %x(echo 2)
  def run3(x) = `echo #{x}`
end
o = C12X.new
p o.run1, o.run2, o.run3(3)
p `echo real`.frozen?
