# Hash#[]= copies an unfrozen plain String key even when it has a singleton class
# (CRuby: "oof"; jdruby: "bar", ruby/spec core/hash/element_set_spec)
key = +"foo"
def key.reverse() "bar" end
h = {}
h[key] = 0
p h.keys[0].reverse
p h.keys[0].frozen?
p h.keys[0].equal?(key)
