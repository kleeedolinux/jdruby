# ObjectSpace::WeakMap: weak keys/values, identity keys, API; WeakRef dies after GC
require 'weakref'
w = ObjectSpace::WeakMap.new
k1, v1 = "a", "x"
w[k1] = v1
w[:sym] = 1
p w[k1], w["a"], w.key?(k1), w.include?(:sym), w.size, w.keys.size, w.values.include?(1)
n = 0; w.each { n += 1 }; p n, w.map { |k, v| v }.include?("x"), w.delete(:sym), w.delete(:nope) { |k| "no #{k}" }, w.size
def mk = WeakRef.new(Object.new)
refs = Array.new(2000) { mk }
5.times { GC.start }
p refs.any? { !_1.weakref_alive? }
kept = Object.new
r = WeakRef.new(kept)
GC.start
p r.weakref_alive?, r.__getobj__.equal?(kept)
