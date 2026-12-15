# Thread#raise keywords (std7): `cause:` sets the cause, other keywords are the Hash message
# (they were taken as the backtrace). Expected (CRuby 4.0.9):
# [RuntimeError, "boom", "c"] / [ArgumentError, "{k: 1}"]
def run(*a, **k)
  t = Thread.new { sleep 5 }
  sleep 0.05
  t.raise(*a, **k)
  t.join
rescue Exception => e
  e
end
c = StandardError.new("c")
e = run(RuntimeError, "boom", cause: c)
p [e.class, e.message, e.cause&.message]
e = run(ArgumentError, k: 1)
p [e.class, e.message]
