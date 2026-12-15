# roda: routing tree app driven through Rack::MockRequest
require "roda"
require "rack/mock"
class App < Roda
  plugin :json
  plugin :all_verbs
  route do |r|
    r.root { "root" }
    r.on "posts" do
      r.is Integer do |id|
        r.get { { id: id, ok: true } }
        r.delete { response.status = 204; "" }
      end
      r.get(String) { |s| "slug #{s}" }
      r.post { "created #{r.params['t']}" }
    end
    r.redirect "/"
  end
end
m = Rack::MockRequest.new(App.freeze.app)
[[:get, "/"], [:get, "/posts/3"], [:delete, "/posts/3"], [:get, "/posts/hello"], [:post, "/posts?t=x"], [:get, "/nope"]].each do |verb, path|
  res = m.request(verb.to_s.upcase, path)
  p [verb, path, res.status, res.body, res["Content-Type"], res["Location"]]
end
