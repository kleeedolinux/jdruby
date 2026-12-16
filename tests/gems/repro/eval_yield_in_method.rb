# eval("yield") inside a method yields to the method's block (CRuby: :in_method twice).
# jdruby: LocalJumpError "no block given (yield)" (eval code does not see the frame's block)
def m = eval("yield")
p m { :in_method }
def n(&) = binding.eval("yield")
p n { :in_method }
