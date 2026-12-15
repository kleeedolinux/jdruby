# actioncable connection/stream_test (2 F) probe: which path does Stream#write take?
# run from the actioncable dir: jdruby -Ilib -Itest -r<this> test/connection/stream_test.rb
require "action_cable"
ActionCable::Connection::Stream.prepend(Module.new do
  def write(data)
    $stderr.puts "PROBE write stream_send=#{@stream_send.inspect[0, 60]} io=#{@rack_hijack_io.class} lock=#{@write_lock.locked?}"
    r = super
    $stderr.puts "PROBE -> #{r.inspect}"
    r
  rescue Exception => e
    $stderr.puts "PROBE raised #{e.class}: #{e.message}"
    raise
  end
end)
