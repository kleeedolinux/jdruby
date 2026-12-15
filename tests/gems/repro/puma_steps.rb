# Bisect puma_logwriter: load puma, then log_writer.rb's own requires one by one.
require "rubygems"
require "puma"
p Puma.autoload?(:LogWriter)
require "puma/null_io"
p Puma.autoload?(:LogWriter)
require "puma/error_logger"
p Puma.autoload?(:LogWriter)
require "puma/log_writer"
p Puma::LogWriter
