# Regexp.union of Strings in a non-UTF-8 encoding builds a regexp in that encoding (AR sqlite
# table_structure_sql with an EUC-JP column name)
e = "まみむ".encode("EUC-JP")
r = Regexp.union("id", "a$b", e, "from")
p r.encoding, r.source.encoding, r =~ "x まみむ".encode("EUC-JP"), r.source == Regexp.union("id", "a$b").source + "|" + e + "|from"
p Regexp.union(e).encoding, (Regexp.union(e, "é") rescue $!.class)
s = "ア".encode("Shift_JIS")
p Regexp.union(s, "b").encoding, Regexp.union(s, "b") =~ "xア".encode("Shift_JIS")
