# Experiment: tests/gems/activesupport.rb with RUBY_ENGINE redefined to "ruby" (chat 22888).
Object.send(:remove_const, :RUBY_ENGINE)
RUBY_ENGINE = "ruby"
require "rubygems"
load File.expand_path("../activesupport.rb", __dir__)
