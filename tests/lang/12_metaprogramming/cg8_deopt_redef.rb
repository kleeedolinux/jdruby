# Core operators redefined while compiled code that assumed the builtin is
# running (ADR-0003: the code deoptimises to the interpreter at its next
# deopt point): mid hot loop, mid deep recursion, from a callee several
# frames below the speculating frame, via eval, inside a rescued call, and
# redefined back to the original.

class Integer
  alias_method :__orig_add, :+
  alias_method :__orig_lt, :<
end
class Float
  alias_method :__orig_fmul, :*
end

def plus_hack!
  Integer.class_eval { def +(o) = __orig_add(o).__orig_add(1000) }
end

def plus_restore!
  Integer.class_eval { alias_method :+, :__orig_add }
end

def deep(k, at)
  if k == 0
    plus_hack! if at
    0
  else
    deep(k - 1, at)
  end
end

# recursion: the redefinition happens 5 frames below, in the middle of it
def rec(n, trigger)
  return n if n < 2
  deep(5, true) if n == trigger
  rec(n - 1, trigger) + rec(n - 2, trigger)
end

300.times { rec(10, -1) }
p rec(12, -1)
r = rec(12, 7)
plus_restore!
p r
p rec(12, -1)

# hot loop: a callee redefines the operator after 3000 iterations
def loop_sum(n, at)
  i = 0
  s = 0
  while i < n
    s = s + i
    deep(3, true) if i == at
    i += 1
  end
  s
end
p loop_sum(5000, -1)
p loop_sum(5000, 3000)
plus_restore!
p loop_sum(5000, -1)

# float loop with raw doubles live across the deopt point
def fl(n, at)
  i = 0
  x = 1.0
  y = 0.0
  while i < n
    y = y + x * 0.5
    if i == at
      eval("class Float; def *(o) = 7.0; end")
    end
    i += 1
  end
  [y, x]
end
p fl(4000, -1)
p fl(4000, 2500)
class Float
  alias_method :*, :__orig_fmul
end
p fl(4000, -1)

# redefinition inside a call whose exception is rescued
def boom!
  plus_hack!
  raise "x"
end
def resc(n, at)
  i = 0
  s = 0
  while i < n
    begin
      boom! if i == at
    rescue
      s = s + 1
    end
    s = s + 1
    i += 1
  end
  s
end
p resc(3000, -1)
p resc(3000, 2000)
plus_restore!
p resc(3000, -1)

# comparison redefined mid loop, then back to the original
def cmp_loop(n)
  i = 0
  c = 0
  while i < n
    c += 1 if i < 10
    if i == 2500
      Integer.class_eval { def <(o) = true }
    end
    if i == 2600
      Integer.class_eval { alias_method :<, :__orig_lt }
    end
    i += 1
  end
  c
end
p cmp_loop(4000)
p cmp_loop(4000)
