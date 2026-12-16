# pg's PG::Connection#escape (StringValueCStr) rejected plain strings with
# "string contains null byte" under jdruby (Rails activerecord postgresql adapter).
require "pg"
c = PG.connect(dbname: "activerecord_unittest")
["abc", "it's", "", "x" * 40, "abc".encode("UTF-8"), :sym.to_s, 12.to_s, "café", ("y" * 100)[10, 20], "a".b].each do |s|
  begin
    p [s.bytesize, c.escape(s)]
  rescue => e
    p [s, e.class, e.message]
  end
end
p c.exec("select 1 as x").to_a
c.close
