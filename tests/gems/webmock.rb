require "faraday"
require "webmock"
include WebMock::API
WebMock.enable!
stub_request(:get, "http://example.test/a").with(query: { "x" => "1" }).to_return(status: 201, body: "hi", headers: { "X-A" => "b" })
stub_request(:post, %r{example\.test/p}).to_return { |r| { body: r.body.upcase } }
r = Faraday.get("http://example.test/a?x=1")
p [r.status, r.body, r.headers["x-a"]]
p Faraday.post("http://example.test/post", "abc").body
begin
  Faraday.get("http://example.test/none")
rescue WebMock::NetConnectNotAllowedError => e
  puts e.message.lines.first.strip
end
p WebMock::RequestRegistry.instance.times_executed(WebMock::RequestPattern.new(:get, "http://example.test/a?x=1"))
require "net/http"
p Net::HTTP.get(URI("http://example.test/a?x=1"))
