# debug preload (-r): print every raised exception with its location
TracePoint.new(:raise) { |tp| $stderr.puts "RAISE #{tp.raised_exception.class}: #{tp.raised_exception.message[0, 120]} @ #{tp.path}:#{tp.lineno}" }.enable
