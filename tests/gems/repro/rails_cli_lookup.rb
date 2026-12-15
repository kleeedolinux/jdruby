# `rails new` / `rails --version` outside an app print "rake, version ..." under jdruby:
# Rails::Command.find_by_namespace("application") must find ApplicationCommand.
# CRuby: Rails::Command::ApplicationCommand ... "Rails 8.1.4.1"
require "rails/command"
p Rails::Command.send(:find_by_namespace, "application", "application")
p Rails::Command.send(:find_by_namespace, "version", "version")
Rails::Command.invoke :version, []
