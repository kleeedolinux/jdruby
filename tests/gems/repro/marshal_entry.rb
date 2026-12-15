# activesupport cache_coder_test: Marshal round trip of ActiveSupport::Cache::Entry.
# needs GEM_HOME with activesupport. CRuby: prints true for each line.
require "active_support"
require "active_support/cache"
e = ActiveSupport::Cache::Entry.new("value", expires_in: 60, version: "v1")
d = Marshal.dump(e)
p d.bytesize > 10
x = Marshal.load(d)
p x.value == "value", x.version == "v1"
s = "SERIALIZED:" + Marshal.dump(e)
p Marshal.load(s.delete_prefix!("SERIALIZED:")).value == "value"
