# Root-phase probe: the same string appends from a Rust-driven block
# (Integer#times) and from a while loop. JDRUBY_GC_STATS=1 phases_ms roots=
# should not grow with the iteration count in either form.
s = +""
if ARGV[0] == "while"
  i = 0
  while i < 400_000
    s << "item " << i.to_s << "\n"
    i += 1
  end
else
  400_000.times { |i| s << "item " << i.to_s << "\n" }
end
p s.size
