# yj6: Proc#call redefined while a frame block is already bound.
$kept = []
def run(&blk)
  r = []
  3.times do |i|
    if i == 1
      Proc.class_eval do
        alias_method :__yj6_orig_call, :call
        def call(*a) = ($kept << self; __yj6_orig_call(*a))
      end
    end
    r << blk.call(i)
  end
  r
end
p run { |x| x * 10 }
GC.start
k = $kept.dup
p k.size
p k.map { |b| b.__yj6_orig_call(5) }
