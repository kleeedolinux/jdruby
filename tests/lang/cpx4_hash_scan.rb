# cpx4: small-Hash identity scan before hashing
r = []
h = { a: 1, "s" => 2, 3 => 4, nil => 5, 1.5 => 6, [1] => 7 }
r << h[:a] << h["s"] << h[+"s"] << h[3] << h[3.0] << h[nil] << h[1.5] << h[[1]] << h[:b] << h[4]
k = [1, 2]
h2 = { k => :x }
k << 3
r << h2[k] << h2[[1, 2]] << h2.rehash[k]
s = +"abc"
h3 = { s => 1 }
s << "d"
r << h3[s] << h3["abc"]
h4 = {}.compare_by_identity
a = "x".dup
h4[a] = 1
r << h4[a] << h4["x".dup] << h4.key?(a)
h5 = { 1 => :one }
h5[1] = :uno
h5[2] = :dos
r << h5 << h5.fetch(2) << h5.key?(3) << h5.delete(1) << h5
dyn = "dyn_#{rand(1)}".to_sym
h6 = { dyn => 1 }
r << h6[:dyn_0] << h6[dyn]
class K; def hash = 1; def eql?(o) = o.is_a?(K); end
h7 = { K.new => :k }
r << h7[K.new]
h8 = Hash.new { |hh, kk| hh[kk] = kk.to_s * 2 }
r << h8[:q] << h8[:q] << h8.size
p r
