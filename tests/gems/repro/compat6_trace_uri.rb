# -r helper: report where uri.rb / uri/version.rb get loaded from (compat6 debugging)
TracePoint.new(:script_compiled) do |tp|
  path = tp.instance_variable_get(:@path) rescue nil
end
module Kernel
  alias_method :__c6_require, :require
  def require(name)
    if name.to_s =~ /\Auri(\/version)?\z|\/uri\.rb\z/
      $stderr.puts "C6REQ #{name} from #{caller(1, 3).join(' | ')}"
    end
    __c6_require(name)
  end
end
at_exit { $stderr.puts "C6FEAT " + $LOADED_FEATURES.grep(/uri\/version/).inspect }
