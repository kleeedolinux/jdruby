begin
  Foo9
rescue NameError => e
  p e.message, e.backtrace[0].sub(/\A.*?:/, "F:")
end
class X9
  def self.const_missing(n) = super
end
begin
  X9::Q
rescue NameError => e
  p e.message, e.backtrace[0, 2].map { |l| l.sub(/\A.*?:/, "F:") }
end
begin
  Object.const_missing(:Bar9)
rescue NameError => e
  p e.backtrace[0].sub(/\A.*?:/, "F:")
end
