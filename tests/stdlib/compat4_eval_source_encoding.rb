# eval/module_eval/instance_eval of a non-UTF-8 String: the string's encoding is the source
# encoding (CRuby), so EUC-JP literals parse and keep EUC-JP (i18n interpolation_compiler).
src = "\"\xA4\xB3\xA4\xF3\" + 'x'".dup.force_encoding("EUC-JP")
r = eval(src)
p r.encoding, r.bytes.size, r.valid_encoding?
m = Module.new
m.module_eval("def self.s = \"\xA4\xB3%{a}\xA4\xF3\"".dup.force_encoding("EUC-JP"))
p m.s.encoding, m.s.bytesize
o = Object.new
p o.instance_eval("\"\xA4\xB3\"".dup.force_encoding("EUC-JP")).encoding
begin
  eval("\"\xA4\xB3\#{'ゆ'}\"".dup.force_encoding("EUC-JP"))
rescue SyntaxError, StandardError => e
  p e.class
end
# Shift_JIS source
p eval("\"\x82\xA0\"".dup.force_encoding("Shift_JIS")).encoding
# binary source, high bytes in literal
p eval("\"\xFF\"".b).encoding
# a magic comment inside the eval'd code wins
p eval("# encoding: euc-jp\n\"\xA4\xB3\"".b).encoding
p eval("__LINE__".dup.force_encoding("EUC-JP"), nil, "f", 7)
p eval("[__LINE__, __FILE__]".b)
p((eval("\n\nraise %q(x)".b, nil, "g.rb", 3) rescue $!.backtrace[0]))
