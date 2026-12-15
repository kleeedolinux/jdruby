# Binding of a block that escapes the creating call (stored by a method,
# read and written later, also after the creating method returned), and a
# user redefinition of a core iterator (each, times) that uses blk.binding.
$keep = nil
def keep(&b) = ($keep = b)
def bget(n) = $keep.binding.local_variable_get(n)
def bset(n, v) = $keep.binding.local_variable_set(n, v)

def e1
  a = 1
  keep { }
  a = 2
  r = bget(:a)
  bset(:a, 5)
  [r, a]
end

def e2
  q = 7
  keep { }
  q = 8
  nil
end

def e3
  w = 1
  pr = proc { }
  w = 3
  pr.binding.local_variable_get(:w)
end

r = nil
300.times { e2; x = bget(:q); r = [e1, x, e3] }
p r

def t1
  s = :before
  [1].each { }
  s
end

def t2
  u = 10
  3.times { }
  u
end

300.times { t1; t2 }

class Array
  def each(&b)
    $seen = b.binding.local_variable_get(:s)
    b.binding.local_variable_set(:s, :after)
    self
  end
end

class Integer
  def times(&b) = ($keep = b; self)
end

r2 = [t1, $seen]
r3 = t2
bset(:u, 99)
p [r2, r3, bget(:u)]
