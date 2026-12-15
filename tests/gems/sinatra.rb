require "sinatra/base"
class App < Sinatra::Base
  set :environment, :test
  get("/") { "hello" }
  get("/n/:x") { "x=#{params[:x]}" }
end
r = Rack::MockRequest.new(App)
p r.get("/").body, r.get("/n/5").body, r.get("/nope").status
# the same app over a real socket (puma, single mode, in-process)
require "puma"
require "puma/server"
require "net/http"
srv = Puma::Server.new(App, nil, min_threads: 1, max_threads: 1, log_writer: Puma::LogWriter.null)
port = srv.add_tcp_listener("127.0.0.1", 0).addr[1]
srv.run
p Net::HTTP.get(URI("http://127.0.0.1:#{port}/n/hi"))
srv.stop(true)
