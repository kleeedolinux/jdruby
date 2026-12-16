# compat7: Marshal of Time writes offset + zone like time.c time_mdump; round trips.
ENV["TZ"] = "UTC"
u = Time.utc(2020, 1, 2, 3, 4, 5)
p Marshal.dump(u)
p Marshal.dump([u, u])
f = Time.new(2020, 1, 2, 3, 4, 5, "+03:00")
p Marshal.dump(f)
l = Time.at(1_600_000_000)
p Marshal.dump(l)
[u, f, l, Time.at(1_600_000_000, 123_456_789, :nsec, in: "-02:00")].each do |t|
  r = Marshal.load(Marshal.dump(t))
  p [r == t, r.utc?, r.utc_offset, r.zone, r.nsec]
end
ENV["TZ"] = "America/New_York"
n = Time.local(2021, 7, 1, 12)
r = Marshal.load(Marshal.dump(n))
p [r == n, r.zone, r.utc_offset, r.utc?]
