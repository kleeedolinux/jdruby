# actionview ERB handler (template/handlers/erb.rb:62): reads $2 after String#gsub on a
# binary string to find the "<%# encoding: X %>" magic comment.
flag = '#.*coding[:=]\s*(\S+)[ \t]*'
tag = Regexp.new("\\A(<%#{flag}-?%>)[ \\t]*")
src = "<%# encoding: ISO-8859-1 %>hello \xFCmlat".b
erb = src.gsub(tag, "")
p $2, erb
s = "hello \xFCmlat".dup.force_encoding("ISO-8859-1")
p s.valid_encoding?, s.encoding
p "<%# encoding: ISO-8859-1 %>\n<% %>\nhi".b.gsub(tag, ""), $1, $2
p "abc".gsub(/(b)/, "x"), $1, $~&.pre_match
