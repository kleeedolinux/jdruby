# yj10: which part of micro/array_slice.rb is slow. usage: ruby yj10_slice_parts.rb <part>
a = Array.new(1000) { |i| i }
s = 0
def spl(*r) = r.size
part = ARGV[0]
t0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
200_000.times do |i|
  case part
  when "aref" then s += a[i % 500, 400].size
  when "first" then s += a.first(300).size
  when "drop" then s += a.drop(700).size
  when "dup" then s += a.dup.size
  when "splat" then b = a[i % 500, 400]; s += spl(*b)
  end
end
p s
STDERR.puts format("%s %.3f", part, Process.clock_gettime(Process::CLOCK_MONOTONIC) - t0)
