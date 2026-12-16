require "rack"
require "rack/mock_request"
io = File.open(File::NULL, "w")
env = Rack::MockRequest.env_for "/test", "HTTP_CONNECTION" => "upgrade", "HTTP_UPGRADE" => "websocket"
env["rack.hijack"] = -> { env["rack.hijack_io"] = io }
p env["rack.hijack"].class
p env.key?("rack.hijack")
r = env["rack.hijack"].call
p r.equal?(io)
p env.keys.grep(/hijack/)
