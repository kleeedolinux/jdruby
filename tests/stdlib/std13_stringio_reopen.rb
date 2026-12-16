# StringIO#reopen(other) shares the other's state (CRuby strio_copy)
require "stringio"
a = StringIO.new(+"hello\nworld\n")
b = StringIO.new(+"x")
b.reopen(a)
p b.gets
p a.pos
p a.gets
p b.eof?
b.write("!")
p a.string
a.rewind
p [a.pos, b.pos, a.string.equal?(b.string)]
b.reopen(+"fresh")
p [b.read, a.read]
c = StringIO.new
c.reopen(c)
c.write("q")
p c.string
