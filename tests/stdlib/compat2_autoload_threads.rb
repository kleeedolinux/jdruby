# Concurrent autoload (crash1 signature #4, Rails 500s): while one thread runs the
# autoload, the constant is visible only to it; other threads wait for the require.
$started = []
autoload :Compat2Slow, File.join(__dir__, "compat2_autoload/slow.rb")
r = 4.times.map { Thread.new { begin; Compat2Slow.create; rescue Exception => e; e.class.name; end } }.map(&:value)
p r
module Compat2NS; end
Compat2NS.autoload :Bad, File.join(__dir__, "compat2_autoload/bad.rb")
r = 3.times.map { Thread.new { begin; Compat2NS::Bad; rescue LoadError, NameError => e; e.class.name; end } }.map(&:value)
p r.uniq.size <= 2, r.include?("LoadError")
