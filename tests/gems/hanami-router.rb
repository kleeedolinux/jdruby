require "hanami/router"
require "rack/mock"
app = Hanami::Router.new do
  root to: ->(env) { [200, {}, ["root"]] }
  get "/books/:id", to: ->(env) { [200, {}, ["book #{env['router.params'][:id]}"]] }, as: :book
  post "/books", to: ->(env) { [201, {}, ["created"]] }
  scope "admin" do
    get "/x/*rest", to: ->(env) { [200, {}, [env["router.params"][:rest].to_s]] }
  end
  redirect "/old", to: "/books/1", code: 301
end
req = Rack::MockRequest.new(app)
%w[/ /books/7 /admin/x/a/b /old /nope].each do |pa|
  r = req.get(pa)
  p [pa, r.status, r.body, r["Location"]]
end
p req.post("/books").body
p app.path(:book, id: 3)
