# Two promotions separated by an idle pause (libLLVM text trimmed between):
#   JDRUBY_TIERLOG=1 jdruby refault.rb   (compare JDRUBY_LLVM_TRIM=0)
def f(n) = n < 2 ? n : f(n - 1) + f(n - 2)
def g(n) = n < 2 ? n : g(n - 1) + g(n - 2)
f(25)
sleep 0.4
g(25)
sleep 0.2
