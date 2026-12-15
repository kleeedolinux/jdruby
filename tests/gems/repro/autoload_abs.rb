# puma.rb pattern: autoload with an absolute path without extension ("#{__dir__}/x"),
# the target file then loaded through require_relative from a sibling, whose
# `class LogWriter` must define the constant (CRuby). Variant: with rubygems loaded.
require "rubygems" if ARGV[0] == "gems"
module PM
  autoload :LogWriter, "#{__dir__}/autoload_self/pm_log_writer"
end
require_relative "autoload_self/pm_log_writer"
p PM::LogWriter
