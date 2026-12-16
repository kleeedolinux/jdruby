# cg18: baseline code the parent compiles after a fork must not be
# overwritten by code the forked child compiles (the baseline code memory is
# a MAP_SHARED memfd: both processes appended at the same offset).
eval("def warm(x) = (x * 3) - 1")
50.times { |i| warm(i) } # the code chunk exists before the fork

20.times do |k|
  eval("def pa#{k}(x) = (x * #{k + 3}) - #{k}")
  eval("def cb#{k}(x, y) = [x, y, #{k}].sum.to_s.size + (x > y ? x : y)")
end

go_r, go_w = IO.pipe
done_r, done_w = IO.pipe
pid = fork do
  go_w.close
  done_r.close
  go_r.read(1) # parent has compiled its methods
  s = 0
  20.times { |k| 60.times { |i| s += send(:"cb#{k}", i, k) } }
  done_w.write("#{s}\n")
  done_w.close
  exit!(0)
end
go_r.close
done_w.close
sum = 0
20.times { |k| 60.times { |i| sum += send(:"pa#{k}", i) } }
go_w.write("g")
go_w.close
child = done_r.read
Process.wait(pid)
again = 0
20.times { |k| 60.times { |i| again += send(:"pa#{k}", i) } }
p [sum, again, sum == again, child.to_i > 0]
