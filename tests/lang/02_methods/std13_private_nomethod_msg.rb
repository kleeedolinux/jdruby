# NoMethodError for a private/protected method names the visibility (AR attribute_methods)
c = Class.new do
  def title = 1
  def title=(v); end
  def title? = true
  private :title, :title=, :title?
  def prot = 2
  protected :prot
end
o = c.new
[-> { o.title }, -> { o.title = 1 }, -> { o.title? }, -> { o.prot }, -> { o.nope }, -> { o.public_send(:title) }].each do |l|
  l.call
rescue NoMethodError => e
  p [e.message.sub(/#<Class:0x\h+>/, "C"), e.name]
end
# also through `super` from a user method_missing (ActiveModel::AttributeMethods)
d = Class.new do
  def method_missing(name, *args) = super
  def respond_to_missing?(*) = false
  private def secret = 1
end
x = d.new
[-> { x.secret }, -> { x.other }].each do |l|
  l.call
rescue NoMethodError => e
  p e.message.sub(/#<Class:0x\h+>/, "C")
end
# method_defined? ignores private methods (Kernel#open), so AR generates relation methods
m = Module.new
p m.method_defined?(:open), Object.method_defined?(:open), Object.private_method_defined?(:open)
p Class.new.method_defined?(:puts), Class.new.method_defined?(:to_s)
