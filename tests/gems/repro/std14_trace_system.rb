# debug preload (-r): show ENV's and the real environment's BUNDLE_* at each Kernel#system
module Kernel
  alias_method :__std14_system, :system
  def system(*a, **k)
    $stderr.puts "SYSTEM #{a.first(4).inspect} ENV=#{ENV.to_h.select { |x, _| x.start_with?("BUNDLE", "RUBYOPT") }.inspect}"
    $stderr.puts "  real: " + `env`.lines.grep(/^(BUNDLE|RUBYOPT)/).map(&:chomp).join(" ")
    __std14_system(*a, **k)
  end
end
