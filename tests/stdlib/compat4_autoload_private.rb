# A constant that becomes private while it is autoloaded: the qualified reference that
# triggered the autoload raises NameError; lexical lookup still works (zeitwerk).
module M; end
M.autoload(:X, File.join(__dir__, "compat4_autoload_private", "x.rb"))
begin
  p M::X
rescue NameError => e
  p e.class, e.message
end
p M.module_eval("X")
begin
  M::X
rescue NameError => e
  p e.message
end
p M.const_get(:X)
