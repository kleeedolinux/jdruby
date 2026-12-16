# Closing an IO that another thread is blocked reading: the reader gets IOError
# ("stream closed in another thread"), CRuby 4.0.9: [IOError, "stream closed in another thread"]
r, w = IO.pipe
t = Thread.new do
  r.read(1)
rescue => e
  e
end
Thread.pass until t.stop?
r.close
v = t.value
p [v.class, v.message]
w.close
