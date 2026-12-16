require "compat7_threads"

# A raises after B entered its own blocking C call (B's buffer is innermost).
res = []
ts = [
  Thread.new { begin; C7T.blocking_raise(20_000, "a"); rescue => e; res << [:a, e.message]; end },
  Thread.new { sleep 0.002; res << [:b, C7T.blocking_ok(80_000)] },
]
ts.each(&:join)
p res.sort

# Many threads, interleaved raises and returns, several rounds.
3.times do |round|
  out = Array.new(8)
  ths = 8.times.map do |i|
    Thread.new do
      d = ((i * 7 + round * 3) % 5 + 1) * 3000
      out[i] = if i.odd?
        begin
          C7T.blocking_raise(d, "t#{i}")
        rescue RuntimeError => e
          e.message
        end
      else
        C7T.blocking_ok(d)
      end
    end
  end
  ths.each(&:join)
  p out
end

# rb_protect in one thread while another raises.
r = []
t1 = Thread.new { r << [:p, C7T.protected_raise(30_000)] }
t2 = Thread.new { begin; C7T.blocking_raise(5_000, "x"); rescue => e; r << [:x, e.message]; end }
[t1, t2].each(&:join)
p r.sort
puts "done"
