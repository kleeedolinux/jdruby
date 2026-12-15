# Structs (by pointer and by value), unions, nested/arrays, callbacks, enums, pointers.
class Point < Native::Struct
  layout :x, :int, :y, :int
end
class Vec3 < Native::Struct
  layout :x, :double, :y, :double, :z, :double
end
class Mixed < Native::Struct
  field :c, :char
  field :d, :double
  field :s, :short
end
class FPair < Native::Struct
  layout :a, :float, :b, :float
end
class IF < Native::Struct
  layout :i, :int, :f, :float
end
class Rect < Native::Struct
  field :tl, Point
  field :br, Point
  field :tag, :char, 8
end
class Num < Native::Union
  layout :i, :int64, :d, :double, :b, [:uint8, 8]
end

p [Point.size, Point.align, Vec3.size, Mixed.size, Mixed.offset_of(:d), Mixed.offset_of(:s), Rect.size, Num.size]

m = Native.compile_c(<<~C)
  typedef struct { int x, y; } Point;
  typedef struct { double x, y, z; } Vec3;
  typedef struct { float a, b; } FPair;
  typedef struct { int i; float f; } IF;
  typedef struct { Point tl, br; char tag[8]; } Rect;
  Point padd(Point a, Point b) { Point r = { a.x + b.x, a.y + b.y }; return r; }
  Vec3 vscale(Vec3 v, double k) { Vec3 r = { v.x * k, v.y * k, v.z * k }; return r; }
  double vdot(Vec3 a, Vec3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
  FPair fswap(FPair p) { FPair r = { p.b, p.a }; return r; }
  IF ifmix(IF p) { IF r = { p.i * 2, p.f / 2 }; return r; }
  int area(const Rect *r) { return (r->br.x - r->tl.x) * (r->br.y - r->tl.y); }
  void grow(Rect *r, int d) { r->br.x += d; r->br.y += d; r->tag[0] = 'G'; }
  typedef int (*binop)(int, int);
  int apply(binop f, int a, int b) { return f(a, b); }
  double fold(double (*f)(double, double), const double *xs, int n) {
    double acc = xs[0]; for (int i = 1; i < n; i++) acc = f(acc, xs[i]); return acc;
  }
  enum color { RED, GREEN = 5, BLUE };
  enum color next_color(enum color c) { return c == RED ? GREEN : BLUE; }
  int counter = 7;
  const char *greet(void) { return "hi from C"; }
C

padd = m.fn(:padd, [Point, Point], Point)
r = padd.call(Point.new(x: 1, y: 2), Point.new(x: 10, y: 20))
p r.class, r.x, r.y, r.to_h
v = m.fn(:vscale, [Vec3, :double], Vec3).call(Vec3.new(x: 1, y: 2, z: 3), 2.5)
p v.to_h
p m.fn(:vdot, [Vec3, Vec3], :double).call(Vec3.new(x: 1, y: 2, z: 3), Vec3.new(x: 4, y: 5, z: 6))
p m.fn(:fswap, [FPair], FPair).call(FPair.new(a: 1.5, b: -2.5)).to_h
p m.fn(:ifmix, [IF], IF).call(IF.new(i: 21, f: 3.0)).to_h

rect = Rect.new
rect.tl.x = 1
rect.tl.y = 2
rect[:br] = { x: 4, y: 6 }
rect.tag = "ab"
p m.fn(:area, [:pointer], :int).call(rect)
m.fn(:grow, [Rect.by_ref, :int], :void).call(rect, 2)
p rect.br.to_h, rect.tag

u = Num.new
u.d = 1.0
p u.i == [1.0].pack("d").unpack1("q"), u.b
u.i = -1
p u.b

add = Native.callback([:int, :int], :int) { |a, b| a * 100 + b }
apply = m.fn(:apply, [callback = [:callback, [:int, :int], :int], :int, :int], :int)
p apply.call(add, 3, 4)
p apply.call(proc { |a, b| a - b }, 3, 4)
p apply.call(->(a, b) { a ** b }, 2, 10)
xs = Native.alloc(8 * 4)
xs.put_array(:double, 0, [1.0, 2.0, 3.0, 4.0])
p m.fn(:fold, [[:callback, [:double, :double], :double], :pointer, :int], :double).call(proc { |a, b| a * b }, xs, 4)

Color = Native.enum(:red, [:green, 5], :blue)
nc = m.fn(:next_color, [Color], Color)
p nc.call(:red), nc.call(:green), nc.call(5), Color[:blue], Color[6]
g = m.global(:counter, :int)
p g.value
g.value = 99
p g.value
p m.fn(:greet, [], :string).call
p m.symbols.sort.first(4)

# qsort with a Ruby comparator over a C int array
module LibC
  extend Native::Library
  lib "c"
  callback :cmp, [:pointer, :pointer], :int
  fn :qsort, [:pointer, :size_t, :size_t, :cmp], :void
  fn :bsearch, [:pointer, :pointer, :size_t, :size_t, :cmp], :pointer
end
data = [5, 3, 9, 1, 7, 2, 8, 6, 4, 0]
arr = Native.alloc(4 * data.size)
arr.put_array(:int, 0, data)
calls = 0
cmp = proc { |a, b| calls += 1; a.get(:int) <=> b.get(:int) }
LibC.qsort(arr, data.size, 4, cmp)
p arr.get_array(:int, 0, data.size), calls > 0
LibC.qsort(arr, data.size, 4, proc { |a, b| b.read_int <=> a.read_int })
p arr.get_array(:int, 0, data.size)
key = Native.alloc(4)
key.put(:int, 0, 3)
hit = LibC.bsearch(key, arr, data.size, 4, proc { |a, b| b.read_int <=> a.read_int })
p hit.read_int, (hit.address - arr.address) / 4

# pointers
pt = Native.alloc(16)
pt.put(:int64, 0, 2**40)
pt.put(:double, 8, 0.25)
p pt.get(:int64, 0), pt.get(:double, 8), pt.size, (pt + 8).size, (pt + 8).get(:double)
s = Native.string("abc")
p s.to_s, s.size, s.get_bytes(0, 4)
sl = pt.slice(4, 8)
p sl.size
nul = Native::Pointer::NULL
p nul.null?, nul == nil, Native::Pointer.new(pt.address) == pt
st = Point.new(Native.alloc(Point.size))
st.x = 5
p st.to_ptr.get(:int, 0)
