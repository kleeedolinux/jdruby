# cg26: without the `# jdruby: typed` magic comment `#:` signatures are plain
# comments, as on CRuby: a call that violates one runs normally (zeitwerk
# 2.8.3 passes nil / Pathname where its RBS says String).
#: (String) -> String
def camel(s) = s.to_s.capitalize

#: (String | Integer, Integer) -> String
def pair(a, b) = "#{a}-#{b}"

p camel(nil)
p camel(:abc)
p pair(1, 2)
p pair("x", 3.5)
20.times { camel(nil); pair(nil, nil) }
p :ok
