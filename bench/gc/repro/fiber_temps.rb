# Regression: builtins keep Values only in heap Vecs, rooted by the per-thread
# "temps" net (every allocation while a builtin runs). A Fiber suspended inside
# such a builtin used to share the net with the resumer, whose builtin return
# truncated it: the fiber's Values were collected while still in use.
ok = 0
4.times do |t|
  # Enumerable#sort_by on a non-Array: to_vec collects fresh Strings into a
  # Rust Vec, then yields each one (and the block suspends the fiber)
  f = Fiber.new { ("aa".."zz").sort_by { |s| Fiber.yield; s.reverse } }
  r = nil
  i = 0
  while f.alive?
    # resume from inside a builtin (Integer#times), whose return truncates
    1.times { r = f.resume }
    GC.start if (i += 1) % 40 == 0
    Array.new(30) { |k| "xx#{k}" + "y" * (k % 7) }
  end
  ok += 1 if r == ("aa".."zz").sort_by { |s| s.reverse }
end
p ok
