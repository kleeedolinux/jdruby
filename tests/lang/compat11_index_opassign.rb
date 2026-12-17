# compat11: self[k] op= v calls private [] / []= (receiver self)
class PrivIdx
  def initialize = @h = {a: 1}
  def run
    self[:a] += 1
    self[:b] ||= 5
    self[:a] &&= self[:a] * 10
    @h
  end
  private
  def [](k) = @h[k]
  def []=(k, v)
    @h[k] = v
  end
end
p PrivIdx.new.run
begin
  o = PrivIdx.new
  o[:a] += 1
rescue NoMethodError => e
  p e.class
end
