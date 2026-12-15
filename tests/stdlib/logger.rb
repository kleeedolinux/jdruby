require "logger"
require "stringio"
io = StringIO.new
l = Logger.new(io)
l.formatter = proc { |sev, _t, prog, msg| "#{sev}|#{prog}|#{msg}\n" }
l.info("hello"); l.debug("dbg"); l.level = Logger::WARN; l.info("hidden"); l.warn("w"); l.error { "blk" }
l.progname = "app"; l.fatal("f")
puts io.string
p l.level, l.warn?, l.info?, Logger::SEV_LABEL rescue p $!
io2 = StringIO.new
l2 = Logger.new(io2, progname: "p")
l2.info("m")
p io2.string.sub(/\[.*?\]/, "[T]")
l3 = Logger.new(nil); l3.info("x")
p Logger::Severity.constants.sort
