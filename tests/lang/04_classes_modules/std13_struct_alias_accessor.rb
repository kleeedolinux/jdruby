# alias_method of a Struct member reader/writer keeps the member (actionview form_helper Post)
P = Struct.new(:title, :body, :secret, :persisted) do
  alias_method :secret?, :secret
  alias_method :persisted?, :persisted
  alias set_body body=
end
x = P.new("T", "B", 1, false)
p [x.secret?, x.persisted?, x.title]
x.set_body("C")
p x.body
p P.instance_method(:secret?).name, P.instance_method(:secret?).original_name
class P
  alias tt title
end
p x.tt
p x.method(:secret?).call
p P.public_instance_method(:secret?).bind_call(x)
D = Data.define(:a, :b) do
  alias_method :bb, :b
end
p D.new(a: 1, b: 2).bb
