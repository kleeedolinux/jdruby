# rspec-mocks must restore a stubbed module_function singleton method after reset
require 'rspec/mocks'
module M3
  def f(x) = x * 2
  module_function :f
end
include RSpec::Mocks::ExampleMethods
RSpec::Mocks.setup
allow(M3).to receive(:f).and_return(1)
p M3.f(5)
RSpec::Mocks.verify
RSpec::Mocks.teardown
p M3.respond_to?(:f), (M3.f(5) rescue $!.class)
p M3.singleton_class.instance_methods(false), M3.singleton_class.private_instance_methods(false)
