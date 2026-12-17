# compat9 gem smoke: Sinatra app through Rack::Test (routes, params, halt, filters, json, erb)
require "sinatra/base"
require "rack/test"
class App9 < Sinatra::Base
  set :environment, :test
  before { @who = params["who"] || "world" }
  get("/") { "hello #{@who}" }
  get("/n/:id") { |id| "id=#{id.to_i * 2}" }
  post("/echo") { request.body.read.reverse }
  get("/halt") { halt 418, "teapot" }
  get("/erb") { erb "<%= [1, 2].sum %>-<%= @who %>" }
  not_found { "nf" }
end
include Rack::Test::Methods
def app = App9
[["/", nil], ["/?who=jd", nil], ["/n/21", nil], ["/halt", nil], ["/erb?who=x", nil], ["/nope", nil]].each do |path, _|
  get path
  p [path, last_response.status, last_response.body, last_response.content_type]
end
post "/echo", "abc"
p [last_response.status, last_response.body]
