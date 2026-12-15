# webrick: serve one request over a real socket (servlet proc + 404)
require "webrick"
require "net/http"
srv = WEBrick::HTTPServer.new(BindAddress: "127.0.0.1", Port: 0, Logger: WEBrick::Log.new(File::NULL), AccessLog: [])
srv.mount_proc("/hi") { |req, res| res["Content-Type"] = "text/plain"; res.body = "hi #{req.query["n"]}" }
port = srv.config[:Port]
t = Thread.new { srv.start }
sleep 0.05 until srv.status == :Running
r = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/hi?n=3"))
p r.code, r.body, r["content-type"]
p Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/nope")).code
srv.shutdown
t.join
