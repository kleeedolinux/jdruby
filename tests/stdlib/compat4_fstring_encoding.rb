# String#-@ dedup keeps the encoding of 7-bit strings (ActiveRecord respect_internal_encoding)
a = -"id"
x = "id".encode("EUC-JP")
p x.encoding, (-x).encoding, (-x).equal?(-x.dup), (-x).equal?(a)
p (-"id".b).encoding, (-"id".dup.force_encoding("US-ASCII")).encoding
y = "id".dup.force_encoding("Windows-31J").freeze
p((-y).encoding, (-y).frozen?)
# conversion of 7-bit strings re-tags them
p "abc".encode("EUC-JP").encoding, "abc".dup.force_encoding("US-ASCII").encode("Shift_JIS").encoding
