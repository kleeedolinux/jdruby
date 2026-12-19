Warning[:experimental] = false
require "compat13_ractors"

p C13Ractors.state
C13Ractors.assign(nil, ["main"], "C main")
GC.start
p Thread.new { C13Ractors.state }.value
Thread.new { C13Ractors.assign(false, ["updated"], "C updated") }.join
GC.start(full_mark: false)
p C13Ractors.state

p Ractor.new {
  before = C13Ractors.state
  C13Ractors.assign(:one, :two, "C child")
  GC.start
  [before, Thread.new { C13Ractors.state }.value]
}.value
GC.start
p C13Ractors.state

obj = [+"text"]
p [C13Ractors.shareable(nil), C13Ractors.shareable(obj), C13Ractors.shareable(obj.dup.freeze)]
copy = C13Ractors.make(obj, true)
p [C13Ractors.shareable(copy), copy.equal?(obj), copy.first.equal?(obj.first)]
p [obj.frozen?, obj.first.frozen?, copy.frozen?, copy.first.frozen?]
p [C13Ractors.make(obj, false).equal?(obj), obj.first.frozen?, C13Ractors.shareable(obj)]

def C13Ractors.check_streams
  saved = [$stdin, $stdout, $stderr]
  changed = [$stdout, $stderr, $stdout]
  begin
    writes = []
    trace_var(:$stdout) { writes << :ruby } if Ractor.main?
    begin
      set_streams(*changed)
    ensure
      untrace_var(:$stdout) if Ractor.main?
    end
    GC.start
    result = [streams == changed, [$stdin, $stdout, $stderr] == changed,
              Thread.new { streams }.value == changed, process_streams, writes]
    $stdin, $stdout, $stderr = saved
    result << (streams == saved) << process_streams
  ensure
    set_streams(*saved)
  end
end
p C13Ractors.check_streams
p Ractor.new { C13Ractors.check_streams }.value
p [C13Ractors.streams == [$stdin, $stdout, $stderr], C13Ractors.process_streams]

port = Ractor::Port.new
values = [[], {}, +"word"]
p values.map { |v| C13Ractors.object_type(v) }
port.send(values.dup, move: true)
GC.start
p values.map { |v| C13Ractors.object_type(v) }
p port.receive.map { |v| C13Ractors.object_type(v) }
