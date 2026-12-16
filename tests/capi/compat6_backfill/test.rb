require "compat6_backfill"
require "objspace"

o = Object.new
p C6.iv(o, 42)
p o.instance_variables
p o.instance_variable_get(:@c6)

p C6.id2str(:plain_sym)
p C6.id2str(:"café")
p C6.id2str(:"+")

s = +"dyn#{rand(1)}"
r = C6.interned(s)
p r
p r[0].equal?("dyn0".dup.freeze.then { |x| -x })

p C6.range(1, 5, false)
p C6.range(1, 5, true)
p C6.range(-3, -1, false)
p C6.range(20, 30, false)
p C6.range_values_other(1..)
p C6.range_values_other(3.step(9, 2)) rescue p $!.class
p C6.range_values_other(Object.new)

S = Struct.new(:a, :b)
st = S.new(1, 2)
p C6.struct(st)
p st

p C6.data_define

b = C6.blob
p ObjectSpace.memsize_of(b) >= 4096

p C6.buf_cat(+"ascii", "UTF-8")
p C6.buf_cat("x".b, "UTF-8")
p C6.buf_cat(+"café", "UTF-8")
p C6.buf_cat("".encode("US-ASCII"), "UTF-8")

rd, wr = IO.pipe
p C6.nonblock(rd)
p rd.read_nonblock(1, exception: false)
wr.write("z")
p rd.read_nonblock(1)

p C6.stack_check
def deep(n) = n.zero? ? C6.stack_check : deep(n - 1)
p deep(200)
p C6.write_past_len
