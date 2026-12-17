def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
/foo/ =~ "TEST123"
t(1) { [Regexp.last_match(:test), Regexp.last_match(1), Regexp.last_match(Object.new), Regexp.last_match("test")] }
/(?<test>[A-Z]+.*)/ =~ "TEST123"
t(2) { Regexp.last_match(:test) }
t(3) { Regexp.last_match(:missing) }
t(4) { Regexp.last_match("missing") }
t(5) { Regexp.last_match(Object.new) }
t(6) { [Regexp.last_match(0), Regexp.last_match(5)] }
t(7) { [/cat/.hash == /dog/.hash, /dog/m.hash == /dog/m.hash, /cat/ix.hash == /cat/ixn.hash, /cat/.hash == /cat/ix.hash] }
t(8) { h = {1 => 2}; i = {}.compare_by_identity; i[1] = 2; [h == i, i == h, h.eql?(i), h == {1 => 2}] }
o = Object.new
def o.foo = 1
t(81) { [{} == {}.compare_by_identity, {}.compare_by_identity.eql?({})] }
t(9) { o.method(:foo).to_proc.binding.receiver.equal?(o) }
n = Object.new
n.define_singleton_method(:to_str) { (+"\xFF").force_encoding("UTF-8") }
t(10) { Module.new { alias_method n, :to_s } }
