# compat10: break/next/redo outside any loop or block in a method or class body are a
# SyntaxError at eval/load time (also when the def body is lowered lazily)
["def m; redo; end", "def m; break; end", "def m; next; end", "module C10M; break; end",
 "class C10C; next; end", "def m; begin; break; rescue; end; end"].each do |src|
  eval(src)
  p :no_error
rescue SyntaxError => e
  p e.class
end
# valid ones
eval("def m1; [1].each { break }; while true; break; end; [1].each { next }; -> { next 1 }; :ok; end")
p m1
eval("def m2; x = 0; begin; x += 1; end while (x < 3 && (next_ok = true)); x; end")
p m2
p [1, 2, 3].map { |x| next x * 2 if x > 1; x }
