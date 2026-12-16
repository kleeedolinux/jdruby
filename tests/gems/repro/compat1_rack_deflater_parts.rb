# rack Deflater streams each body part through GzipWriter#write + #flush; a client reading
# part by part with an auto-detecting Inflate must see "foo" after the first part
# (rack spec_deflater "does not raise when a client aborts reading").
require "rack"
require "zlib"
body = Object.new
def body.each = (yield("foo"); yield("bar"))
app = ->(_env) { [200, { "content-type" => "text/plain" }, body] }
env = Rack::MockRequest.env_for("/", "HTTP_ACCEPT_ENCODING" => "gzip")
_s, _h, b = Rack::Deflater.new(app).call(env)
inf = Zlib::Inflate.new(Zlib::MAX_WBITS + 32)
parts = []
b.each { |part| parts << [part.bytesize > 0, inf.inflate(part)] }
p parts.map(&:last).reject(&:empty?)
p parts.size >= 2
