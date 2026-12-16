# dup/clone call a user-defined initialize_copy (concurrent-ruby MutableStruct); clock_gettime
# rejects unknown units
class Dc3
  attr_reader :log
  def initialize = (@log = [])
  def initialize_copy(o)
    super
    @log = [:copied]
  end
end
p Dc3.new.dup.log, Dc3.new.clone.log
S3c = Struct.new(:a) do
  def initialize_copy(o)
    super
    self.a = :copied
  end
end
p S3c.new(1).dup.a, S3c.new(1).clone.a
p((Process.clock_gettime(Process::CLOCK_MONOTONIC, :foo) rescue $!.class))
p Process.clock_gettime(Process::CLOCK_MONOTONIC, :nanosecond).class
