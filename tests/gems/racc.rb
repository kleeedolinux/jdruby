require "racc/parser"
p Racc::Parser::Racc_Runtime_Core_Version_C rescue p $!.class
p defined?(Racc::Cparse) ? :cparse : :ruby
