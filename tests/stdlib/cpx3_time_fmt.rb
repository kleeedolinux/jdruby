# cpx3: Time#subsec / #to_r build their Rational directly and strftime's numeric
# directives take a one-allocation path: same values and text as CRuby.
require "time"
ts = [
  Time.utc(2026, 12, 17, 10, 5, 9, 123_456.789r),
  Time.utc(2026, 1, 2, 3, 4, 5),
  Time.at(0).utc, Time.at(1, 500_000_000, :nsec).utc, Time.at(-1, 250, :usec).utc,
  Time.at(1_700_000_000, 1, :nsec).utc, Time.at(Rational(7, 3)).utc, Time.utc(5, 6, 7, 8, 9, 10),
  Time.utc(12345, 1, 1), Time.new(2026, 7, 4, 23, 59, 59.5, "+05:30"), Time.new(1999, 12, 31, 0, 0, 0, "-08:00"),
]
fmts = ["%Y-%m-%dT%H:%M:%S.%6N%z", "%y %C %m %d %e %j %H %I %k %l %M %S %L %N %3N %9N %12N %u %w %U %W %V %G %g %s",
        "%-Y %-m %-d %-H %-M %-S %-j %_Y %_m %_d %_H %0e %0k %10Y %5m %05d %-5d %_5d %^b %#B %10N %-N %:z %::z %z %Z %%",
        "%F %T %D %R %r %c %x %X %v","%010Y|%3H|%1S|%02u|%_3j|%-I|%p|%P"]
ts.each do |t|
  p [t.subsec, t.subsec.class, t.to_r, t.nsec, t.usec, t.to_f.round(6)]
  fmts.each { |f| puts t.strftime(f) }
  puts t.iso8601, t.iso8601(3), t.xmlschema(9), t.utc.xmlschema(6), t.rfc2822, t.httpdate, t.to_s
end
p ts[0].subsec.frozen?, ts[0].to_r.frozen?, (ts[3] - ts[2]).class, ts[3] - ts[2], ts[0] <=> ts[1], ts[4].subsec
p Time.at(1.5).utc.subsec, Time.at(0, 999_999_999, :nsec).utc.subsec, Time.at(0, 1000, :usec).utc.subsec, Time.at(3).utc.subsec
p ts[0].round(3).subsec, ts[0].floor(1).subsec, ts[0].ceil(2).subsec, Time.at(Rational(1, 3)).utc.subsec, Time.at(Rational(-1, 3)).utc.to_r
