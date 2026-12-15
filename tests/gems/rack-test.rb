# rack-test: drive a Rack app with get/post/cookies/follow_redirect!
require "rack/test"
require "rack"
APP = Rack::Builder.new do
  map("/set") { run ->(e) { [302, { "set-cookie" => "c=v; path=/", "location" => "/get" }, []] } }
  map("/get") { run ->(e) { [200, { "content-type" => "text/plain" }, ["cookie=#{Rack::Request.new(e).cookies["c"]}"]] } }
  map("/post") { run ->(e) { r = Rack::Request.new(e); [201, {}, ["#{r.request_method} #{r.params["a"]}"]] } }
end
class T
  include Rack::Test::Methods
  def app = APP
end
t = T.new
t.get "/set"
p t.last_response.status
t.follow_redirect!
p t.last_response.body, t.last_request.path
t.post "/post", a: "z"
p t.last_response.status, t.last_response.body
