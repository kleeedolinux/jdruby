# activestorage engine.rb: nested InheritableOptions inside OrderedOptions.
# CRuby: true / :a / :a  (needs GEM_HOME with activesupport)
require "active_support"
require "active_support/ordered_options"
c = ActiveSupport::OrderedOptions.new
c.paths = ActiveSupport::OrderedOptions.new
c.queues = ActiveSupport::InheritableOptions.new
p c.queues.is_a?(Hash)
c.queues.analysis = :a
p c.queues.analysis
p c[:queues][:analysis]
