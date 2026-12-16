# Backtrace labels of eval'ed code: the label of the code that called eval (CRuby), and no
# "in '?'" frame for string instance_eval/class_eval.
def m = eval("raise 'y'")
p((m rescue $!.backtrace[0..1]))
p((1.times { eval("raise 'z'") } rescue $!.backtrace[0]))
def n = Object.new.instance_eval("raise 'z'")
p((n rescue $!.backtrace))
p((Module.new.class_eval("raise 'z'") rescue $!.backtrace))
p((eval("\n\nraise 'x'", nil, "g.rb", 3) rescue $!.backtrace[0]))
def k = [1].map { |x| eval("caller(0, 1)[0]") }
p k
p((eval("eval('raise %q(w)')") rescue $!.backtrace[0..2]))
