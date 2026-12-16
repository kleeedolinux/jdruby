# $< is ARGF and read-only
p $<.equal?(ARGF), $<.class
begin
  eval("$< = 1")
rescue NameError => e
  p e.message
end
