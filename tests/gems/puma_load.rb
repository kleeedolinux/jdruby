# puma under load: 8 client threads x 100 keep-alive requests each on persistent
# connections (Net::HTTP.start), plus 50 fresh connections, against puma with 4 threads.
# Expected output: keepalive 800/800 / fresh 50/50 / bodies ok / stopped
require "puma"
require "puma/configuration"
require "puma/launcher"
require "net/http"
require "socket"
port = TCPServer.open("127.0.0.1", 0) { |s| s.addr[1] }
hits = Queue.new
app = lambda do |env|
  hits << 1
  [200, { "content-type" => "text/plain" }, ["ok #{env["PATH_INFO"]}"]]
end
conf = Puma::Configuration.new do |c|
  c.bind "tcp://127.0.0.1:#{port}"
  c.app app
  c.workers 0
  c.threads 1, 4
  c.quiet
  c.log_requests false
end
launcher = Puma::Launcher.new(conf, log_writer: Puma::LogWriter.null)
th = Thread.new { launcher.run }
50.times do
  break if (Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/up")) rescue nil)
  sleep 0.1
end
bad = Queue.new
ok = Queue.new
clients = 8.times.map do |i|
  Thread.new do
    Net::HTTP.start("127.0.0.1", port) do |http|
      100.times do |j|
        r = http.get("/c#{i}/#{j}")
        (r.code == "200" && r.body == "ok /c#{i}/#{j}") ? ok << 1 : bad << [i, j, r.code, r.body]
      end
    end
  rescue => e
    bad << e
  end
end
clients.each { |t| t.join(120) or bad << :timeout }
puts "keepalive #{ok.size}/800"
fresh = 0
50.times { |k| r = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/f#{k}")); fresh += 1 if r.body == "ok /f#{k}" }
puts "fresh #{fresh}/50"
puts(bad.empty? ? "bodies ok" : "bad #{bad.size}: #{bad.pop.inspect}")
launcher.stop
th.join(5)
puts "stopped"
