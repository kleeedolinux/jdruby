# autoload edge cases (zeitwerk): private constant of an autoloaded module, autoload that
# does not define its constant
require 'tmpdir'
Dir.mktmpdir do |d|
  File.write("#{d}/m3.rb", "module M3\n  X = :X\n  private_constant :X\nend\n")
  Object.autoload(:M3, "#{d}/m3.rb")
  p((M3::X rescue $!.class))
  p M3.module_eval('X')
  p((M3::X rescue $!.class))
  File.write("#{d}/x3.rb", "Y3 = :typo\n")
  Object.autoload(:X3, "#{d}/x3.rb")
  p((X3 rescue $!.class))
  p Object.constants.include?(:X3), Object.const_defined?(:X3, false), Object.autoload?(:X3)
  Object.send(:remove_const, :Y3)
end
