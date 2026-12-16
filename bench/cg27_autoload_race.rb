# cg27: concurrent autoload race (Rails crash_campaign app_flow: 500 with
# "uninitialized constant ActiveRecord::Relation::QueryAttribute::StatementCache").
# A thread that references a constant whose autoload another thread is running
# must wait for it (CRuby 4.0.9: [:ok, :ok, :ok, :ok]). JDRuby: the other
# threads raise NameError. Run: jdruby bench/cg27_autoload_race.rb
require "tmpdir"
dir = Dir.mktmpdir("cg27al")
File.write(File.join(dir, "sc.rb"), "module M\n  sleep 0.05\n  class SC; end\nend\n")
module M
  class R
    class Q
      def self.get = SC
    end
  end
end
M.autoload :SC, File.join(dir, "sc.rb")
ts = 4.times.map { Thread.new { begin; M::R::Q.get; :ok; rescue NameError => e; e.message; end } }
p ts.map(&:value)
