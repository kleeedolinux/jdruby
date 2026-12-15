# Experiment: the Rails smoke (tests/gems/rails.rb) with RUBY_ENGINE redefined to "ruby",
# to see how far Rails gets once the RUBY_ENGINE question (chat 22888) is settled.
Object.send(:remove_const, :RUBY_ENGINE)
RUBY_ENGINE = "ruby"
require "rubygems"
load File.expand_path("../rails.rb", __dir__)
