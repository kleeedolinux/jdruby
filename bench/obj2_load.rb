# obj2: in-process request load for `rails runner` (no server): N requests over the scaffold pages.
n = (ENV["OBJ2_N"] || "600").to_i
app = Rails.application
req = Rack::MockRequest.new(app)
codes = Hash.new(0)
n.times do |i|
  r = case i % 4
      when 0 then req.get("/posts", "HTTP_HOST" => "localhost")
      when 1 then req.get("/authors", "HTTP_HOST" => "localhost")
      when 2 then req.get("/posts/new", "HTTP_HOST" => "localhost")
      else req.get("/", "HTTP_HOST" => "localhost")
      end
  codes[r.status] += 1
end
GC.start
STDERR.puts "obj2_load done #{n} #{codes.inspect} rss_kb=#{File.read('/proc/self/status')[/VmRSS:\s+(\d+)/, 1]} hwm_kb=#{File.read('/proc/self/status')[/VmHWM:\s+(\d+)/, 1]}"
