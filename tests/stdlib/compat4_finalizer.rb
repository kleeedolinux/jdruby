# ObjectSpace.define_finalizer: procs run (with the object id) once the object is dead
$done = []
FIN = proc { |id| $done << id.class }
def mk(n) = n.times { ObjectSpace.define_finalizer(Object.new, FIN) }
mk(100)
3.times { GC.start }
Thread.pass
p $done.size > 50, $done.uniq
keep = Object.new
ObjectSpace.define_finalizer(keep, proc { $done << :kept })
def mk2 = Object.new.tap { |x| ObjectSpace.define_finalizer(x, proc { $done << :undefined }); ObjectSpace.undefine_finalizer(x) }
mk2
3.times { GC.start }
Thread.pass
p $done.include?(:kept), $done.include?(:undefined)
p ObjectSpace.define_finalizer(Object.new, pr = proc {}) == [0, pr]
p((ObjectSpace.define_finalizer(1, proc {}) rescue $!.class))
p((ObjectSpace.define_finalizer("".freeze, proc {}) rescue $!.class))
p((ObjectSpace.define_finalizer(Object.new, 5) rescue $!.class))
p ObjectSpace.define_finalizer(x = Object.new, proc { puts "fin at exit" }).size
at_exit { puts "at_exit first" }
ObjectSpace.define_finalizer(y = "s".dup, proc { |id| puts "second #{id.class}" })
