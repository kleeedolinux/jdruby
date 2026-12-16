# require of a path through a symlinked directory records the path as given in $LOADED_FEATURES
require 'tmpdir'
require 'fileutils'
Dir.mktmpdir do |d|
  Dir.chdir(d) do
    FileUtils.mkdir_p('real')
    File.write('real/real_x.rb', '')
    FileUtils.ln_s('real', 'sym')
    FileUtils.ln_s(File.expand_path('real/real_x.rb'), 'sym/sym_x.rb')
    sym_x = File.expand_path('sym/sym_x.rb')
    p require(sym_x)
    p $LOADED_FEATURES.last == sym_x
    p require(File.expand_path('real/real_x.rb'))
  end
end
