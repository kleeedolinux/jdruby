# activejob argument_serialization_test:148: JSON.dump of a String subclass instance.
# Needs GEM_HOME (json 3.3.0 C ext). CRuby: "\"x\"" / "[\"x\"]"
require "json"
class MyStr < String; end
p JSON.dump(MyStr.new("x"))
p JSON.dump([MyStr.new("x")])
