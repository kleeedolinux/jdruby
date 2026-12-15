# repro (std11, actionview render_test line_number off by one: 12 failures):
# ActionView compiles templates with module_eval(source, file, 0) where the first source
# line is the `def` header, so template line 1 is reported as line 1. CRuby prints
# ["t.erb:1", "t.erb:-1", "t.erb:6"]; the line must be lineno + (source line - 1).
m = Module.new
m.module_eval("def a\n  raise 'x'\nend", "t.erb", 0)
o = Object.new.extend(m)
r = []
begin; o.a; rescue => e; r << e.backtrace[0][/\At\.erb:-?\d+/]; end
m.module_eval("def b\n  raise 'y'\nend", "t.erb", -2)
begin; o.b; rescue => e; r << e.backtrace[0][/\At\.erb:-?\d+/]; end
m.module_eval("def c\n  raise 'z'\nend", "t.erb", 5)
begin; o.c; rescue => e; r << e.backtrace[0][/\At\.erb:-?\d+/]; end
p r
