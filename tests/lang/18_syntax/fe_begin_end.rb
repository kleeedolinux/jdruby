puts "main 1"
BEGIN { puts "begin 1"; $b = 1 }
END { puts "end 1" }
3.times { |i| END { puts "end in loop #{i}" } }
def reg(x)
  END { puts "end in method #{x}" }
end
reg(1)
reg(2)
at_exit { puts "at_exit" }
BEGIN { puts "begin 2 #{$b}" }
puts "main 2"
p __method__
def mm = __method__
p mm
