# Bundler evaluates gemspecs with eval(src, TOPLEVEL_BINDING.dup, path): __dir__ inside must
# be File.dirname(path). jdruby: NameError "undefined local variable or method '__dir__'".
# CRuby: "/tmp/x" / "/tmp/x" / true
p eval("__dir__", TOPLEVEL_BINDING.dup, "/tmp/x/a.gemspec")
p eval("__dir__", binding, "/tmp/x/b.rb")
p method(:__dir__).owner == Kernel
