# sqlite3 results follow Encoding.default_internal (activerecord base_test
# test_respect_internal_encoding). CRuby: ["EUC-JP", "EUC-JP"]
require "sqlite3"
db = SQLite3::Database.new(":memory:")
db.execute("create table t (なまえ text)")
db.execute("insert into t values ('x')")
Encoding.default_internal = "EUC-JP"
st = db.prepare("select * from t")
p st.columns.map { |c| c.encoding.name }
p db.execute("select * from t").flatten.map { |c| c.encoding.name }
