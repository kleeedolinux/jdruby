# WeakRef to an unreferenced object / anonymous class becomes dead after GC (dry-struct compile_spec)
require 'weakref'
def mk_obj = WeakRef.new(Object.new)
def mk_cls = WeakRef.new(Class.new)
def mk_cls_sub = WeakRef.new(Class.new(Struct.new(:a)))
os = Array.new(1000) { mk_obj }
cs = Array.new(1000) { mk_cls }
ss = Array.new(1000) { mk_cls_sub }
3.times { GC.start }
p os.any? { !_1.weakref_alive? }, cs.any? { !_1.weakref_alive? }, ss.any? { !_1.weakref_alive? }
