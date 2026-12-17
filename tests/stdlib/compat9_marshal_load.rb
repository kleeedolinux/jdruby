class UserRegexp9 < Regexp; end
r = Marshal.load(Marshal.dump(UserRegexp9.new("a")))
p r.class, r.source, r =~ "xa"
r = Marshal.load(Marshal.dump(Regexp.new("a".encode("UTF-32LE"))))
p r.encoding
t = Time.at(0).utc
t.instance_variable_set(:@foo, "bar")
p Marshal.load(Marshal.dump(t)).instance_variable_get(:@foo)
p Marshal.load(Marshal.dump(/x/i)).options
