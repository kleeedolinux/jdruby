require "puma"
require "puma/configuration"
require "puma/launcher"
require "net/http"
require "socket"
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
  res = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/x")) rescue (sleep 0.1; next)
  break
end
p res&.code, res&.body
launcher.stop
th.join(5)
puts "stopped"
