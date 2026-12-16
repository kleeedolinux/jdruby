# -r helper: print the String that PG::Connection#escape rejects (compat6 debugging)
require "pg"
PG::Connection.prepend(Module.new do
  def escape(s)
    super
  rescue ArgumentError
    $stderr.puts "C6ESC #{s.inspect} enc=#{s.encoding} bytes=#{s.bytes.first(40).inspect} frozen=#{s.frozen?}"
    raise
  end
end)
