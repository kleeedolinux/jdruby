class C13Probe
  attr_reader :seen
  def initialize(equivalent)
    @equivalent = equivalent
    @seen = 0
  end
  def hash = 23
  def eql?(key)
    @seen += 1
    @equivalent
  end
end
stored = C13Probe.new(false)
probe = C13Probe.new(true)
h = {stored => :stored}
p [h[probe], h.include?(probe), stored.seen, probe.seen]
h = {}
h[:next] = h
p [h.hash == {next: h}.hash, h.hash == {next: {next: h}}.hash]
class C13HashCode
  def to_int = 1.hash
end
obj = Object.new
def obj.hash = C13HashCode.new
p [obj].hash == [1].hash
def obj.inspect = '"abc あ"'.encode('UTF-16BE')
p [obj].inspect
p({k: obj}.inspect)

begin
  old = Encoding.default_external
  Encoding.default_external = Encoding::US_ASCII
  p({"\u3042".to_sym => 1}.inspect)
  Encoding.default_external = Encoding::UTF_32
  p [1].inspect.encoding.name
ensure
  Encoding.default_external = old
end
