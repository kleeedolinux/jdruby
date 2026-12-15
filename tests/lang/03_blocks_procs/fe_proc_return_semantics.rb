def m1
  pr = proc { return 1 }
  pr.call
  2
end
p m1
def m2
  l = lambda { return 1 }
  l.call
  2
end
p m2
def m3 = [1, 2, 3].each { |x| return x * 2 if x == 2 }
p m3
def call_block(&b) = b.call
def m4
  call_block { return :from_block }
  :not_reached
end
p m4
def m5
  r = call_block { next :next_val }
  [:after, r]
end
p m5
def m6
  r = [1, 2, 3].map { |x| next x * 10 if x > 1; x }
  r
end
p m6
def make_proc = proc { return 1 }
begin
  make_proc.call
rescue LocalJumpError => e
  p e.class, e.reason
end
l = ->(x) { return x * 3 }
p l.(2)
def lambda_in_method
  inner = -> { [1, 2].each { |x| return x } ; :none }
  [inner.call, :after]
end
p lambda_in_method
def nested_procs
  outer = proc do
    inner = proc { return :inner_ret }
    inner.call
    :outer_end
  end
  outer.call
  :method_end
end
p nested_procs
def yielder = yield
def m7
  yielder { return :via_yield }
  :no
end
p m7
pr = proc { |x| next x + 1 }
p pr.(1)
def break_in_proc_called_later
  pr = proc { break :b }
  pr
end
begin
  break_in_proc_called_later.call
rescue LocalJumpError => e
  p e.reason
end
def lambda_break = -> { break :lb }.call
p lambda_break
def define_and_call
  self.class.send(:define_method, :dm) { |v| return v + 1 }
  dm(1)
end
p define_and_call
