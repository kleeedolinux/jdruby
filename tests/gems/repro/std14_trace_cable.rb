# debug preload (-r): trace ActionCable ClientSocket state changes and the websocket driver start
TracePoint.new(:call) do |tp|
  next unless tp.path.to_s.include?("action_cable/connection/client_socket.rb") || tp.path.to_s.end_with?("websocket/driver.rb")
  next unless %i[start_driver open begin_close finalize_close start fail_handshake alive? rack_response].include?(tp.method_id)
  st = tp.self.instance_variable_get(:@ready_state)
  $stderr.puts "CALL #{tp.self.class}##{tp.method_id} ready=#{st.inspect} th=#{Thread.current.object_id}"
end.enable
