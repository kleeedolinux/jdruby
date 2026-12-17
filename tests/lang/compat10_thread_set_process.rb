# compat10: Thread locals keys (#to_str, TypeError), frozen thread locals, name=, priority=;
# core Set aliases and argument checks; Process::Sys
k = Object.new
def k.to_str = "c10"
t = Thread.current
t[k] = 1
p t[:c10], t["c10"], t.key?(k)
t.thread_variable_set(k, 2)
p t.thread_variable_get(:c10), t.thread_variable?("c10")
[-> { t[123] }, -> { t.thread_variable_get(123) }, -> { t.key?(Object.new) }].each do |l|
  l.call
rescue TypeError => e
  p [e.class, e.message.sub(/0x\h+/, "XX")]
end
th = Thread.new {}
th.join
th.freeze
begin
  th[:a] = 1
rescue FrozenError => e
  p e.message
end
n = Object.new
def n.to_str = "a thread name"
th2 = Thread.new { sleep }
th2.name = n
p th2.name
begin
  th2.name = "x\0y"
rescue ArgumentError => e
  p e.class
end
th2.priority = 10
p th2.priority
th2.priority = -10
p th2.priority
begin
  th2.priority = Object.new
rescue TypeError => e
  p e.class
end
th2.kill
th2.join
p th.inspect.sub(/0x\h+/, "X"), th.to_s.encoding

p Set.instance_method(:<<) == Set.instance_method(:add), Set.instance_method(:map!) == Set.instance_method(:collect!)
p Set.instance_method(:<=).original_name, Set.instance_method(:filter!).original_name
s = Set[1, 2]
p s.map! { |x| x * 2 }, s.subset?(Set[2, 4, 6]), s <= Set[2, 4]
[-> { s.subset?([2, 4]) }, -> { Set.new(1) }, -> { s.merge(1) }].each do |l|
  l.call
rescue ArgumentError => e
  p e.message
end
p Process::Sys.getuid == Process.uid, Process::Sys.getegid == Process.egid
p Process.getsid.is_a?(Integer)
begin
  Process.euid = Object.new
rescue TypeError => e
  p e.class
end
Process.euid = Process.euid
p :ok
