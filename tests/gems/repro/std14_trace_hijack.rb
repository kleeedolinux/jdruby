# debug preload (-r): trace ActionCable Stream hijack/clean calls
TracePoint.new(:call, :return) do |tp|
  next unless tp.path.to_s.end_with?("action_cable/connection/stream.rb")
  next unless %i[hijack_rack_socket clean_rack_hijack write initialize shutdown close].include?(tp.method_id)
  io = tp.self.instance_variable_get(:@rack_hijack_io)
  $stderr.puts "#{tp.event} #{tp.method_id} io=#{io.inspect} env_hijack=#{tp.self.instance_variable_get(:@socket_object)&.env&.[]("rack.hijack").inspect[0, 40]} th=#{Thread.current.object_id}"
  $stderr.puts caller(2, 14).map { "    #{it}" } if tp.event == :call && tp.method_id == :shutdown
end.enable
