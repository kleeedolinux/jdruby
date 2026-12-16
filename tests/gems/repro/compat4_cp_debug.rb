# compat4: debug helper for activerecord connection_pool_test (ThreadError resurfacing in
# test_zero_connections_means_zero_limit): prints where a ThreadError is raised from.
#   ARCONN=sqlite3 jdruby -Ilib -Itest -r<this> test/cases/connection_pool_test.rb -n ...
TracePoint.new(:raise) do |tp|
  if tp.raised_exception.is_a?(ThreadError)
    $stderr.puts "RAISE ThreadError in #{Thread.current.inspect} at #{tp.path}:#{tp.lineno}"
    $stderr.puts caller(0, 25).map { "  #{_1}" }
  end
end.enable
