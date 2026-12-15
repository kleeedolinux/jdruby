# TLS client for _cross.sh: Net::HTTP https GET to localhost:ARGV[0], verifying against the test CA.
require "openssl"
require "net/http"
require_relative "_fixtures"
store = OpenSSL::X509::Store.new
store.add_cert(OpenSSL::X509::Certificate.new(CA_PEM))
http = Net::HTTP.new("localhost", ARGV[0].to_i)
http.use_ssl = true
http.verify_mode = OpenSSL::SSL::VERIFY_PEER
http.cert_store = store
r = http.get("/verified")
puts "#{defined?(JDTLS) ? "jdruby" : "cruby"} client: #{r.code} #{r.body}"
h2 = Net::HTTP.new("localhost", ARGV[0].to_i)
h2.use_ssl = true
h2.verify_mode = OpenSSL::SSL::VERIFY_NONE
r = h2.get("/unverified")
puts "#{defined?(JDTLS) ? "jdruby" : "cruby"} client: #{r.code} #{r.body}"
