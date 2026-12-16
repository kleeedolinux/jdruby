# yj8: $~ / $_ / return through Binding#eval and procs made in binding evals (== CRuby).
def m1
  b = binding
  "abc" =~ /b/
  b.eval("p $~[0]")
  b.eval('"xyz" =~ /z/')
  p $~[0]
end
m1
def m2
  pr = proc { $~ && $~[0] }
  "q1" =~ /\d/
  p pr.call
  pr.binding.eval("$~ = /q/.match('q')")
  p $~[0], pr.call
end
m2
def m3
  b = binding
  r = b.eval("proc { |x| return x * 2 }")
  r.call(21)
  :not_reached
end
p m3
def m5_make = binding
def m5
  b = m5_make
  pr = b.eval("proc { $~ = /a/.match('a'); 1 }")
  pr.call
  p $~
  begin
    b.eval("proc { return 1 }").call
  rescue LocalJumpError => e
    p e.class
  end
end
m5
def m6
  "zz" =~ /z/
  [1].each { |_| binding.eval("$~ = /y/.match('y')") }
  p $~[0]
end
m6
def m7
  s = +"a-b"
  t = s.gsub(/-/) { binding.eval("$~[0]") + "!" }
  p t
end
m7
class K
  def run = instance_eval("'w' =~ /w/; $~[0]")
end
p K.new.run
def m8
  eval("'e' =~ /e/")
  p $~[0]
end
m8
p :ok
