# activesupport message_metadata_tests: Time inside JSON round trips. Needs GEM_HOME.
require "active_support"
require "active_support/json"
require "active_support/time"
require "active_support/core_ext/object/blank"
t = Time.local(2004)
p JSON.dump({ "t" => t })
p ActiveSupport::JSON.encode({ "t" => t })
p t.to_json
p JSON.generate([t])
r = JSON.load(JSON.dump({ "t" => t }))
p r
p({ "t" => t } == r)
p t == r["t"]
s = "2004-01-01T00:00:00.000+00:00"
p t <=> s
p t.to_datetime <=> s
p s.to_datetime
p t.method(:<=>).owner, t.method(:==).owner
p JSON::VERSION, JSON::Generator rescue p $!
p $LOADED_FEATURES.grep(/json/).first(8)
