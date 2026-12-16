# FileUtils.chmod_R exists; Time subclass arithmetic returns Time; Kernel#open does not dispatch File.open
require 'fileutils'
p FileUtils.respond_to?(:chmod_R), FileUtils.respond_to?(:chown_R), FileUtils.respond_to?(:chmod)
class T2 < Time; end
t = T2.at(0, 500, :millisecond).utc
p t.class, t.round.class, t.round(1).class, (t + 1).class, (t - 1).class, t.floor.class, t.ceil.class, t.getlocal.class, t.dup.class
class << File
  alias c3_open open
  def open(*a) = raise("File.open called")
end
r = Kernel.open(__FILE__) { |f| f.gets }
p r
class << File
  alias open c3_open
end
