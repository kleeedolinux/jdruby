# module_eval(src, file, 0): the second source line is line 1 (ActionView templates)
m = Module.new
m.module_eval("def a\n  raise 'x'\nend", "t.erb", 0)
m.module_eval("def c\n  raise 'z'\nend", "t.erb", 5)
o = Object.new.extend(m)
r = []
begin; o.a; rescue => e; r << e.backtrace[0][/\At\.erb:-?\d+/]; end
begin; o.c; rescue => e; r << e.backtrace[0][/\At\.erb:-?\d+/]; end
p r
p eval("\n__LINE__", nil, "x", 0)
p eval("[__LINE__,\n__LINE__]", nil, "x", 7)
begin
  eval("\n\nraise 'q'", nil, "y.rb", 0)
rescue => e
  p e.backtrace[0][/\Ay\.rb:\d+/]
end
