# a feature already loaded from one $LOAD_PATH dir is not loaded again from an earlier dir
# (rb_feature_p: loaded features are matched by name against every load path entry)
require 'tmpdir'
Dir.mktmpdir do |d|
  %w[a b].each { |x| Dir.mkdir("#{d}/#{x}"); File.write("#{d}/#{x}/c3feat.rb", "$c3 = ($c3 || []) << #{x.inspect}\n") }
  $LOAD_PATH.unshift("#{d}/b")
  p require("c3feat")
  $LOAD_PATH.unshift("#{d}/a")
  p require("c3feat")
  p $c3
  p require("#{d}/a/c3feat.rb")
  p $c3
end
