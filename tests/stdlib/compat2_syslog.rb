# Syslog (the syslog gem's syslog_ext; ruby/spec library/syslog 19 files did not load).
require "syslog"
p Syslog.opened?, Syslog.inspect
Syslog.open("compat2test", Syslog::LOG_PID | Syslog::LOG_NDELAY, Syslog::LOG_LOCAL0) do |s|
  p s.equal?(Syslog), s.opened?, s.ident, s.options, s.facility, s.mask.class
  s.mask = Syslog::LOG_UPTO(Syslog::LOG_ERR)
  p s.mask, Syslog::LOG_MASK(Syslog::LOG_INFO)
  s.debug("%s %d", "hidden", 1)
  begin
    s.log("x", "y")
  rescue TypeError => e
    p e.message
  end
  begin
    s.info
  rescue ArgumentError => e
    p e.message
  end
end
p Syslog.opened?, Syslog.ident
begin
  Syslog.close
rescue RuntimeError => e
  p e.message
end
p Syslog::Constants::LOG_DAEMON, Syslog::Level::LOG_WARNING, Syslog.instance.equal?(Syslog)
