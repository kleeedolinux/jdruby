# faraday with the test adapter (no network) + a request against a local WEBrick-free server
require "faraday"
stubs = Faraday::Adapter::Test::Stubs.new do |s|
  s.get("/x") { [200, { "Content-Type" => "application/json" }, '{"a":1}'] }
  s.post("/y") { |env| [201, {}, env.body.upcase] }
end
c = Faraday.new(url: "http://example.test") do |f|
  f.request :url_encoded
  f.response :json
  f.adapter :test, stubs
end
r = c.get("/x")
p r.status, r.body
r = c.post("/y", { q: "hi" })
p r.status, r.body
