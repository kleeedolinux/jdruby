require "rack"
require "rack/session"
app = Rack::Session::Cookie.new(->(env) { s = env["rack.session"]; s[:n] = (s[:n] || 0) + 1; [200, {}, ["n=#{s[:n]}"]] }, secret: "x" * 64)
req = Rack::MockRequest.new(app)
r1 = req.get("/")
c = r1.headers["set-cookie"].split(";").first
r2 = req.get("/", "HTTP_COOKIE" => c)
p r1.body, r2.body
