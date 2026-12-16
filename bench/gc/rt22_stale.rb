# rt22: is a dead temporary kept alive? MODE=top: temp in the top-level
# frame; MODE=meth: temp in a method frame that returned; MODE=none.
def mk(d) = d == 0 ? [nil, nil] : [mk(d - 1), mk(d - 1)]
def in_method = puts(mk(17).size)
case ENV["MODE"]
when "top" then puts mk(17).size
when "meth" then in_method
when "meth2" then in_method; puts mk(1).size
when "meth3" then in_method; puts mk(17).size # second tree: old one freed?
end
GC.start
GC.start
$stderr.puts "after GC.start x2"
