# Hash#transform_keys! works key by key (break keeps the processed part)
h = {a: 1, b: 2, c: 3, d: 4}
h.transform_keys! { |k| break if k == :c; k.succ }
p h
h = {a: 1, b: 2, c: 3}
p h.transform_keys!(&:succ)
h = {1 => :a, 2 => :b, 3 => :c}
p h.transform_keys! { |k| k + 1 }
h = {a: 1, b: 2, c: 3}
p h.transform_keys!({a: :b, b: :a}) { |k| k.to_s }
p({x: 1}.transform_keys!({y: :z}))
p h.transform_keys!.class
p h.frozen?
begin
  {a: 1}.freeze.transform_keys! { _1 }
rescue => e
  p e.class
end
