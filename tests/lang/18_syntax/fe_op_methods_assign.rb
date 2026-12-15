class Cell
  attr_reader :log
  def initialize = (@v = 1; @log = [])
  def v = (@log << :get; @v)
  def v=(x)
    @log << [:set, x]
    @v = x
  end
  def [](*i) = (@log << [:idx, i]; @v)
  def []=(*i, x)
    @log << [:idxset, i, x]
    @v = x
  end
end
c = Cell.new
c.v += 1
c.v ||= 5
c.v &&= 7
c[1] += 1
c[1, 2] ||= 9
c[] = 3
c[*[4, 5]] = 6
r = (c.v = 42)
p r, c.log
d = Cell.new
x = (d[0] += 10)
p x
y = (d.v ||= 0)
p y
cnt = 0
obj = Cell.new
(cnt += 1; obj).v += 1
p cnt
hh = Hash.new { |h, k| h[k] = [] }
hh[:a] <<= 1 rescue (hh[:a] << 1)
p hh
s = "a"
s += "b"
s <<= 1 rescue s << "c"
p s
A_CONST = [1]
A_CONST << 2
p A_CONST
module Cfg; end
Cfg::OPTS ||= {}
Cfg::OPTS[:x] ||= 1
Cfg::OPTS[:x] += 1
p Cfg::OPTS
@ivar ||= {}
@ivar[:k] ||= []
@ivar[:k] << 1
p @ivar
$gl ||= 0
$gl += 2
p $gl
v = nil
v ||= begin
  :computed
end
p v
k = [1, 2]
k[5] ||= :far
p k
str = "hello"
str[0] = str[0].upcase
str[-1..] = "O!"
p str
