# actionview form_helper_test (5 F): @post.persisted = false; @post.stub(:to_key, nil) { ... }
# after the same call sites already ran on @post: a stale call-site cache must not keep
# calling the class method once a singleton method is defined (CRuby: nil false / [123]).
require "minitest/mock"
class Post
  attr_writer :persisted
  def persisted? = @persisted
  def to_key = [123]
  def id = 123
end
def key_of(o) = o.to_key
def pers(o) = o.persisted?
po = Post.new
po.persisted = true
2000.times { key_of(po); pers(po) }
po.persisted = false
po.stub(:to_key, nil) do
  p key_of(po), pers(po)
end
p key_of(po)
o2 = Post.new
3000.times { key_of(o2) }
def o2.to_key = :single
p key_of(o2)
