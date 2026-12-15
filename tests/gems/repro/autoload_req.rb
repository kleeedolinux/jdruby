# Rails/activesupport/puma/activemodel blocker: `class LogWriter` in a file being loaded by
# `require "pm_log_writer"` while `autoload :LogWriter, "pm_log_writer"` (same spelling)
# is pending. CRuby: the class keyword defines the class. (No rubygems needed.)
$LOAD_PATH.unshift File.join(__dir__, "autoload_self")
module PM
  autoload :LogWriter, "pm_log_writer"
end
require "pm_log_writer"
p PM::LogWriter
