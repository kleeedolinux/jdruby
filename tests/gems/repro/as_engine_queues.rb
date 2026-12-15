# Run from a Rails app dir under `bundle exec`. CRuby: OrderedOptions / InheritableOptions
require "rails"
require "active_storage/engine"
c = Rails::Railtie::Configuration.new
p c.active_storage.class
p c.active_storage.queues.class
p c.active_storage.keys
