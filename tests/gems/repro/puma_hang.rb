# puma smoke hangs under jdruby: same as tests/gems/puma.rb plus a watchdog that dumps
# every thread's backtrace after 8 s.
Thread.new do
  sleep 8
  Thread.list.each { |t| $stderr.puts [t.inspect, *(t.backtrace || []).first(8)].join("\n  ") }
  exit! 3
end
require "puma"
require "puma/configuration"
require "puma/launcher"
require "puma/server"
require "puma/reactor"
require "puma/client"
require "puma/thread_pool"
require "net/http"
require "socket"
if ENV["TRACE"]
  [[Puma::Server, %i[process_client handle_servers new_client]], [TCPServer, %i[accept_nonblock]], [Puma::ThreadPool, %i[<< wait_while_out_of_band_running]],
   [Puma::Reactor, %i[add select_loop wakeup!]], [Puma::Client, %i[eagerly_finish try_to_finish reset]]].each do |k, ms|
    m = Module.new { ms.each { |n| define_method(n) { |*a, **kw, &b| $stderr.puts "> #{k}##{n}"; r = begin; super(*a, **kw, &b); rescue Exception => e; $stderr.puts "! #{k}##{n} #{e.inspect} #{e.backtrace.first(3)}"; raise; end; $stderr.puts "< #{k}##{n} #{r.inspect[0, 60]}"; r } } }
    k.prepend(m)
  end
  IO.singleton_class.prepend(Module.new { def select(*a) = ($stderr.puts("select #{a.inspect}"); r = super; $stderr.puts("selected #{r.inspect}"); r) })
end
port = TCPServer.open("127.0.0.1", 0) { |s| s.addr[1] }
app = ->(env) { [200, { "content-type" => "text/plain" }, ["puma #{env["PATH_INFO"]}"]] }
conf = Puma::Configuration.new do |c|
  c.bind "tcp://127.0.0.1:#{port}"
  c.app app
  c.workers 0
  c.threads 1, 2
  c.quiet
  c.log_requests false
end
launcher = Puma::Launcher.new(conf, log_writer: Puma::LogWriter.null)
th = Thread.new { launcher.run }
res = nil
50.times do
  $stderr.puts "try"
  res = begin
    Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/x"))
  rescue => e
    $stderr.puts e.inspect
    sleep 0.1
    next
  end
  break
end
p res&.code, res&.body
launcher.stop
th.join(5)
puts "stopped"
