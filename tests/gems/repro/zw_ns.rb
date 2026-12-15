# solid_cache eager load: Zeitwerk namespace with both zwns/conns.rb and zwns/conns/.
# CRuby: 1 / Zwns::Conns::Single / ok
# Run with GEM_HOME set (needs zeitwerk).
require "zeitwerk"
module Zwns; end
loader = Zeitwerk::Loader.new
loader.push_dir(File.join(__dir__, "zw_ns/lib/zwns"), namespace: Zwns)
loader.logger = method(:puts) if ENV["ZWLOG"]
loader.setup
p Zwns::Cfg
loader.eager_load
p Zwns::Conns.x
p Zwns::Conns::Single
puts "ok"
