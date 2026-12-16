# A bare identifier that is neither a local nor a method raises NameError (not
# NoMethodError), in methods, blocks and instance_exec'd blocks (rspec-core aggregate
# failures spec: `boom`).
def m1 = boom1
[
  -> { boom2 },
  -> { m1 },
  -> { Object.new.instance_exec { boom3 } },
  -> { Class.new { def x = boom4 }.new.x },
  -> { boom5() },
  -> { self.boom6 },
  -> { proc { boom7 }.call },
  -> { BasicObject.new.instance_eval { boom8 } },
  # a user method_missing that calls super keeps the vcall's NameError
  -> { Class.new { def method_missing(n, *a) = super; def x = boom9 }.new.x },
  -> { Class.new { def method_missing(n, *a, &b) = super(n, *a, &b); def x = boom10 }.new.x },
  -> { Class.new { def method_missing(n, *a) = super; def x = boom11(1) }.new.x },
  -> { Class.new { def method_missing(n, *a) = super; def respond_to_missing?(*) = false }.new.instance_exec { boom12 } },
].each do |f|
  f.call
rescue NameError => e
  p [e.class, e.name, e.message.sub(/0x\h+/, "XX")]
end
