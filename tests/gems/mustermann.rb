require "mustermann"
pat = Mustermann.new("/users/:id/posts/:post_id")
p pat.params("/users/12/posts/7")
p pat.match("/x"), pat.expand(id: 1, post_id: 2)
p Mustermann.new("/*path", type: :sinatra).params("/a/b/c")
p Mustermann.new("/:a(.:fmt)?").params("/x.json")
