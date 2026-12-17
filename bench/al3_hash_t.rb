# al3: lookup / insert / dup time for 12- and 16-entry Hashes (JDRUBY_HASH_SMALL=8 vs 16)
h12 = (1..12).to_h { |i| [:"k#{i}", i] }
s16 = (1..16).to_h { |i| ["key#{i}", i] }
t = Time.now
x = 0
3_000_000.times { x += h12[:k7] + h12[:k12] }
t1 = Time.now
3_000_000.times { x += s16["key9"] + (s16["nope"] || 0) }
t2 = Time.now
1_000_000.times { h12.dup }
t3 = Time.now
500_000.times { g = {}; 14.times { |i| g[i] = i } }
t4 = Time.now
printf("sym12 %.3f str16 %.3f dup12 %.3f ins14 %.3f %d\n", t1 - t, t2 - t1, t3 - t2, t4 - t3, x)
