# Rails initialize! blocker (actionpack middleware/stack.rb:161 `ruby2_keywords def use(klass,
# *args)` then `klass.new(app, *args)`): a Hash captured by a ruby2_keywords method's *rest
# must be passed back as keywords when splatted. CRuby: [:ok, "X-Request-Id"].
class Mw
  def initialize(app, header:) = (@h = header)
  def h = @h
end
class Stack
  def use(klass, *args) = (@args = args; self)
  ruby2_keywords(:use)
  def build = Mw.new(:app, *@args)
end
p [:ok, Stack.new.use(Mw, header: "X-Request-Id").build.h]
def fwd(*a) = Mw.new(*a)
ruby2_keywords(:fwd)
p fwd(:app, header: "h2").h
p Hash.ruby2_keywords_hash?(Hash.ruby2_keywords_hash({a: 1})), Hash.ruby2_keywords_hash?({a: 1})
