# Object#clone copies the singleton class before calling initialize_copy (rspec partial
# doubles on the original are seen by the copy's initialize_copy: concurrent-ruby struct specs)
class C
  def initialize_copy(o)
    p [:init_copy, singleton_methods.sort, (respond_to?(:extra) ? extra : nil)]
    sync { super }
  end
  def sync = yield
end
o = C.new
def o.extra = :from_singleton
def o.sync
  p :singleton_sync
  yield
end
c = o.clone
p c.singleton_methods.sort
d = o.dup
p d.singleton_methods.sort
m = Module.new { def mod_m = :m }
o2 = C.new
o2.extend(m)
o2.clone
s = Struct.new(:a) { def initialize_copy(x); p [:s, singleton_methods]; super; end }.new(1)
def s.q = 1
s.clone
