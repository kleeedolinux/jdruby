# pg gem (C extension through jdruby-capi) against the box's local PostgreSQL 16:
# CRuby 4.0.9 + pg 1.6: prints [["1", "x"]] and "activerecord_unittest".
require "pg"
c = PG.connect(dbname: "activerecord_unittest")
p c.exec("select 1 as a, 'x' as b").values
p c.db
c.close
