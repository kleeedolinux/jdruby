# eval("yield") / binding.eval("yield") inside a method yield to that method's block
def m = eval("yield")
p m { :in_method }
def n(&) = binding.eval("yield")
p n { :in_binding }
def args = eval("yield 1, 2")
p args { |a, b| a + b }
def given = eval("block_given?")
p given { }
p given
def nested = eval("eval('yield 3')")
p nested { |x| x * 2 }
def via_block = [1].map { eval("yield") }
p via_block { :from_block }
def saved
  b = binding
  b
end
bb = saved { :saved_block }
p bb.eval("yield")
def none = eval("yield")
begin
  none
rescue LocalJumpError => e
  p e.class
end
