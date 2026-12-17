class C12A
  def public_one; end
  def self.make_alias(*a)
    alias_method(*a)
  end
end
invalid_utf8 = (+"\xFF").force_encoding(Encoding::UTF_8)
p((C12A.make_alias invalid_utf8, :public_one rescue $!))
p((C12A.send(:alias_method, invalid_utf8, :public_one) rescue $!))
p(({ "a" => 1 }.each_pair(&Object.new.method(:then)) rescue $!))
o = Object.new
def o.foo(k, v); end
p(({ "a" => 1 }.each_pair(&o.method(:foo)) rescue $!))
p(((1 << 64).instance_eval { def foo; end } rescue $!))
