require "rack"
require "rackup"
require "webrick"
require "net/http"
app = ->(env) { [200, { "content-type" => "text/plain" }, ["hi #{env["PATH_INFO"]}"]] }
srv = WEBrick::HTTPServer.new(Port: 0, BindAddress: "127.0.0.1", Logger: WEBrick::Log.new(File::NULL), AccessLog: [])
srv.mount "/", Rackup::Handler::WEBrick, app
port = srv.config[:Port]
th = Thread.new { srv.start }
res = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/abc"))
p res.code, res.body, res["content-type"]
srv.shutdown; th.join
