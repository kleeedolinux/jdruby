# pg LISTEN in one Ruby thread (wait_for_notify -> rb_io_wait in the C extension), NOTIFY
# from another (actioncable's PostgreSQL subscription adapter). CRuby 4.0.9: ["chan", "hi"]
# then :done. jdruby hung (rb_io_wait was a stub returning "ready", the C loop never yielded).
require "pg"
got = nil
l = Thread.new do
  c = PG.connect(dbname: "activerecord_unittest")
  c.exec("LISTEN chan")
  Thread.current[:ready] = true
  c.wait_for_notify(10) { |ch, _pid, payload| got = [ch, payload] }
  c.close
end
Thread.pass until l[:ready]
sleep 0.2
s = PG.connect(dbname: "activerecord_unittest")
s.exec("NOTIFY chan, 'hi'")
l.join
s.close
p got
p :done
