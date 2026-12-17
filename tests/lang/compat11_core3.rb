# compat11: __method__/__callee__ via send and eval, alias equality (Float#quo, false#^,
# Regexp.escape), MatchData#names unique, named_captures(symbolize_names:), Symbol#inspect NUL
def from_send = send(:__method__)
def from_send2 = __send__("__callee__")
def from_eval = eval("__method__")
p from_send, from_send2, from_eval
p eval("__method__")
p Float.instance_method(:quo) == Float.instance_method(:fdiv), 3.0.quo(2)
p false.method(:^) == false.method(:|), nil.method(:^) == nil.method(:|), false ^ 1, nil ^ nil, true ^ true
p Regexp.method(:escape) == Regexp.method(:quote), Regexp.escape("a.b")
m = /(?<hay>.)(?<dot>\.)(?<hay>.)/.match("a.b")
p m.names, m.named_captures, m.named_captures(symbolize_names: true)
p :"\0", :"a\nb", :"\e", :"é\0"
pr = :upcase.to_proc
p pr.parameters, pr.arity, pr.lambda?, pr.parameters(lambda: false), :x.to_proc.parameters
