# compat12: stands in for `require "bundler/setup"; Bundler.require(:default, :test)` in
# sidekiq's test/helper.rb (no Gemfile.lock on the box): activates the installed gems the
# suite needs on both sides (JDRuby ~/compat9w/gems, CRuby ~/cmp1/gems).
$LOADED_FEATURES << "bundler/setup.rb"
gem "minitest", "< 6"
gem "connection_pool", "< 3" rescue nil
module Bundler
  def self.require(*) = nil
end unless defined?(Bundler) && Bundler.respond_to?(:require)
def Bundler.require(*) = nil
require "logger"
require "redis-client"
require "sidekiq"
require "minitest"
require "action_mailer"
require "active_record"
require "csv" rescue nil
