require "rubygems"
require "puma"
require "puma/launcher" # launcher.rb:3 require_relative "log_writer" -> class LogWriter -> NameError
p Puma::LogWriter
