# yj6: Proc#call redefined after call sites are hot (baseline/tier-2 caches filled),
# while a frame block is bound.
$kept = []
$redef = false
def run(n, &blk)
  s = 0
  n.times do |i|
    if $redef && i == 1
      Proc.class_eval do
        alias_method :__yj6_orig_call, :call
        def call(*a) = ($kept << self; __yj6_orig_call(*a))
      end
    end
    s += blk.call(i)
  end
  s
end
def yld(n) = n.times.sum { |i| yield i }
t = 0
20_000.times { t += run(3) { |x| x + 1 } + yld(2) { |x| x } }
p t
$redef = true
p run(3) { |x| x * 10 }
GC.start
k = $kept.dup
p k.size
p k.map { |b| b.__yj6_orig_call(5) }
