# mem1: tier-2 code across Kernel#fork, and survival of a killed compile server.
def fib(n) = n < 2 ? n : fib(n - 1) + fib(n - 2)
def loop_a(n) = (s = 0; i = 0; while i < n; s += i * 3; i += 1; end; s)
def loop_b(n) = (s = 0; i = 0; while i < n; s += i ^ 7; i += 1; end; s)
def loop_c(n) = (s = 0; i = 0; while i < n; s += i % 13; i += 1; end; s)

def kill_servers(tag)
  n = 0
  Dir["/proc/[0-9]*"].each do |d|
    begin
      next unless File.read("#{d}/cmdline").include?("--compile-server")
      next unless File.read("#{d}/environ").include?("MEM1_TAG=#{tag}")
      Process.kill(:KILL, d.split("/").last.to_i)
      n += 1
    rescue StandardError
    end
  end
  n
end

tag = ENV["MEM1_TAG"]
r = []
3.times { r << fib(24) << loop_a(2_000_000) }
puts "parent #{r.uniq.inspect}"
pids = 4.times.map do |k|
  fork do
    x = []
    3.times { x << loop_b(1_000_000 + k) << fib(22) }
    # tier 2: compiled now, in the child (its own compile server)
    x << eval("def child_m(n) = (s = 0; n.times { |i| s += i * #{k + 2} }; s); child_m(100_000)")
    puts "child #{k} #{x.uniq.inspect}"
    exit!(0)
  end
end
pids.each { |p| Process.wait(p) }
puts "children done #{pids.size}"
killed = tag ? kill_servers(tag) : 0
STDERR.puts "killed #{killed} servers"
3.times { r << loop_c(2_000_000) }
puts "after kill #{loop_c(2_000_000)} #{fib(25)}"
puts "eval after kill #{eval('def loop_d(n) = (s = 0; i = 0; while i < n; s += i & 5; i += 1; end; s); loop_d(3_000_000)')}"
begin
  Process.wait
  puts "unexpected child"
rescue Errno::ECHILD
  puts "no stray children"
end
