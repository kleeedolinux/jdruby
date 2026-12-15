# As autoload_req.rb, but the autoload is registered through ActiveSupport::Autoload
# (`extend ActiveSupport::Autoload; autoload :LogWriter, path` -> super from a module).
require "rubygems"
require "active_support/dependencies/autoload"
$LOAD_PATH.unshift File.join(__dir__, "autoload_self")
module PM
  extend ActiveSupport::Autoload
  autoload :LogWriter, "pm_log_writer"
end
p PM.autoload?(:LogWriter)
require "pm_log_writer"
p PM::LogWriter
