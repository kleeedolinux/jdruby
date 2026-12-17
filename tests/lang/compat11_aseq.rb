# compat11: ArithmeticSequence inspect without step, #hash, allocate
p 1.step(10)
p 1.step(10, 3)
p (1..10).step
p (1..10).step(2)
p (1...10).step(2)
p 1.step(10).hash == 1.step(10).hash
p 1.step(10).hash == 1.step(10, 2).hash
p (1..3).step(1).hash == (1..3).step(1).hash
begin
  Enumerator::ArithmeticSequence.allocate
rescue TypeError => e
  p e.message
end
