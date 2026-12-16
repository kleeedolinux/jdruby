# compat2: net-ftp put against ruby/spec's DummyFTP hangs under jdruby (14 spec files
# time out). Run from ~/jdruby/ext/spec: jdruby compat2_ftp_put.rb
def ruby_version_is(*) = yield
def tmp(n, _ = true) = "/tmp/compat2_ftp_#{n}"
require "net/ftp"
require "./library/net-ftp/fixtures/server"
s = NetFTPSpecs::DummyFTP.new
s.serve_once
ftp = Net::FTP.new
ftp.connect(s.hostname, s.server_port)
ftp.binary = true
ftp.passive = false
%i[transfercmd sendport makeport voidresp getresp].each do |m|
  Net::FTP.prepend(Module.new { define_method(m) { |*a, **k, &b| $stderr.puts "> #{m}"; r = super(*a, **k, &b); $stderr.puts "< #{m}"; r } })
end
Net::FTP::BufferedSocket.prepend(Module.new {
  %i[shutdown read write close].each { |m| define_method(m) { |*a, &b| $stderr.puts "  sock #{m}"; super(*a, &b) } }
})
ftp.putbinaryfile("./library/net-ftp/fixtures/putbinaryfile", "binary")
p ftp.last_response
ftp.quit rescue nil
ftp.close
s.stop
