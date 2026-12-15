# `rails --version` / `rails new` fall through to rake under jdruby:
# Rails::Command::VersionCommand.all_commands["version"] is nil.
# CRuby: ["perform"] / ["version"] / true
require "rails/command"
require "rails/commands/version/version_command"
p Rails::Command::VersionCommand.commands.keys
p Rails::Command::VersionCommand.all_commands.keys
p Rails::Command::VersionCommand.all_commands.key?("version")
