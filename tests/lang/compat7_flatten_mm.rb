# compat7: Array#flatten converts elements with rb_check_funcall rules (respond_to?,
# method_missing, NoMethodError = no conversion).
bo = BasicObject.new
p [bo].flatten.size
def bo.method_missing(name, *) = [1, 2]
p [bo].flatten
def bo.respond_to?(name, *) = false
p [bo].flatten.size
def bo.respond_to?(name, *) = true
p [bo].flatten
o = Object.new
def o.method_missing(n, *a) = n == :to_ary ? [3, [4]] : super
p [o, 5].flatten, [o].flatten(1)
q = Object.new
def q.method_missing(n, *a) = super
p [q].flatten.size
r = Object.new
def r.method_missing(n, *a) = n == :to_ary ? 7 : super
begin
  [r].flatten
rescue TypeError => e
  p e.message.sub(/0x\h+/, "")
end
s = Object.new
def s.method_missing(n, *a) = [9]
def s.respond_to_missing?(n, priv) = false
p [s].flatten.size
