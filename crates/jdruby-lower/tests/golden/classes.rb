class A < B
  def self.m = 1
  class << self
    attr_reader :x
  end
end
