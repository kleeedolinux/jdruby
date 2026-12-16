# regexp search in single-byte non-ASCII encodings must continue past high bytes
s = "ab\xE4r cd ef".dup.force_encoding("ISO-8859-1")
p s.split(/\s/)
p s =~ /c/
p s.index(/e/)
p s.scan(/\w+/).size
p s.gsub(/ /, "_")
w = "x\xFFy z".dup.force_encoding("Windows-1252")
p w.split(" "), w.split(/ /)
b = "\xE4 b".b
p b.split(/\s/)
