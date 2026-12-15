# Rails blocker (require "rails" -> active_support/rails.rb:26): active_support.rb:70
# `autoload :Deprecation` (path "active_support/deprecation"), then
# `require "active_support/deprecation"`, whose `class Deprecation` (deprecation.rb:33)
# raises NameError under jdruby. CRuby: the class keyword sees that the autoload's feature
# is the one being required right now and defines the class.
require "rubygems"
require "active_support"
require "rails"
p ActiveSupport::Deprecation
