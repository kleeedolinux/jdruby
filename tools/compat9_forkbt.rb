# compat9 debugging aid: in every forked child, write all thread backtraces to
# /tmp/compat9_forkbt.<pid> after 5 s (finds where a forked child sits).
module Compat9ForkBt
  def fork(*a, &b)
    if b
      super(*a) do
        Compat9ForkBt.arm
        b.call
      end
    else
      pid = super
      Compat9ForkBt.arm if pid.nil?
      pid
    end
  end

  def self.arm
    File.write("/tmp/compat9_forkbt.#{$$}.armed", caller.first(30).join("\n"))
    Thread.new do
      sleep 5
      File.open("/tmp/compat9_forkbt.#{$$}", "w") do |f|
        Thread.list.each { |t| f.puts "#{t.inspect} #{t.status}", *(t.backtrace || []).first(40), "" }
      end
    end
  end
end
Process.singleton_class.prepend(Compat9ForkBt)
Kernel.prepend(Compat9ForkBt)
