def t(n)
  r = begin; yield; rescue Exception => e; "#{e.class}: #{e.message}"; end
  puts "#{n}: #{r.inspect}"
end
module C12M; end
t(1) { C12M.const_missing("HelloMissing") }
t(2) { C12M.const_missing(:HelloMissing) }
t(3) { Object.const_missing("HelloMissing") }
$log = []
parent = Class.new { def foo; end; def bar; end }
Class.new(parent) do
  def self.method_added(n) = $log << [:added, n]
  new.foo
  private :foo
  public :bar
  protected :bar
end
t(4) { $log }
$log = []
Module.new do
  def mod_function; end
  def self.method_added(n) = $log << [:method_added, n]
  def self.singleton_method_added(n) = $log << [:singleton_method_added, n]
  module_function :mod_function
end
t(5) { $log }
$log = []
Class.new(parent) do
  def self.method_added(n) = $log << [:added, n]
  private :foo
  private :foo
end
t(6) { $log }
