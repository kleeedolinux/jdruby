# compat11: Ractor isolation of class variables and constants, allocate/dup, send to a
# terminated Ractor, move keeps frozen
Warning[:experimental] = false
STDERR.reopen(File::NULL) # the failing Ractors report there (thread addresses differ)
def remote_msg(r)
  r.join
  :no_error
rescue Ractor::RemoteError => e
  "#{e.cause.class}: #{e.cause.message}"
end
class C11
  @@cv = +"str"
  CONST = +"str"
  FROZEN = "f".freeze
  NUM = 3
  def self.cv = @@cv
end
STR11 = +"hello"
module M11
  def self.str = STR11
end
def str11 = STR11
str11
p remote_msg(Ractor.new { C11.cv })
p remote_msg(Ractor.new { C11::CONST })
p remote_msg(Ractor.new { str11 })
p remote_msg(Ractor.new { M11.str })
p remote_msg(Ractor.new { C11::NEW_CONST = +"x" })
p Ractor.new { [C11::FROZEN, C11::NUM] }.value
p C11::CONST, C11.cv, STR11
begin
  Ractor.allocate
rescue TypeError => e
  p e.message
end
begin
  Ractor.new {}.dup
rescue TypeError => e
  p e.message
end
r = Ractor.new {}
r.join
begin
  r.send(1)
  p :sent
rescue Ractor::ClosedError
  p :closed
end
r2 = Ractor.new { obj = Ractor.receive; obj.frozen? }
r2.send([Object.new].freeze, move: true)
p r2.value
p Ractor::IsolationError.ancestors.take(4)
p Ractor.new([[]].freeze) { |ary| [ary.frozen?, ary.first.frozen?] }.value
s = String.new.instance_eval { @x = []; freeze }
p Ractor.new(s) { |s| [s.frozen?, s.instance_variable_get(:@x).frozen?] }.value
p Ractor.new { [(Ractor.main[:k] rescue $!.message), ((Ractor.main[:k] = 1) rescue $!.message)] }.value
begin
  Ractor.make_shareable(Proc.new {})
rescue Ractor::Error => e
  p e.class, e.message[/^.+?:/]
end
p Ractor.make_shareable(nil.instance_exec { Proc.new {} }).frozen?
begin
  Ractor.make_shareable(method(:p))
rescue Ractor::Error => e
  p e.class, e.message
end
p Ractor.shareable_proc { 1 }.call
r3 = Ractor.new { :ok }
r3.join
p r3.monitor(Ractor::Port.new)
r4 = Ractor.new { o = [1, 2]; o << o.object_id }
v = r4.value
p v == [1, 2, v.object_id]
r5 = Ractor.new { 'ok' }
rs = 3.times.map { Ractor.new(r5) { |x| begin; x.value; rescue Ractor::Error => e; e.message; end } }
p rs.map(&:value).tally.sort
p eval("__dir__", nil, "foo.rb"), eval("__dir__", nil, "/a/b/foo.rb")
