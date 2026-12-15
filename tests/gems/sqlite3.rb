require "sqlite3"
db = SQLite3::Database.new(":memory:")
db.execute "create table t (a integer, b text)"
db.execute "insert into t values (?, ?)", [1, "x"]
db.execute "insert into t values (?, ?)", [2, "y"]
p db.execute("select * from t order by a")
p db.get_first_value("select count(*) from t")
