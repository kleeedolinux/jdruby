# $LOADED_FEATURES order: a file is added after it finished loading (zeitwerk require hook)
require 'tmpdir'
Dir.mktmpdir do |d|
  File.write("#{d}/c3a.rb", "require 'c3b'\n$in_a = $LOADED_FEATURES.include?(File.join(__dir__, 'c3a.rb'))\n")
  File.write("#{d}/c3b.rb", "\n")
  $LOAD_PATH.unshift(d)
  require 'c3a'
  p File.basename($LOADED_FEATURES.last), File.basename($LOADED_FEATURES[-2]), $in_a
end
