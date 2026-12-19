# Six clients, each on one persistent connection, send four GETs
# (index, show, new, json) per POST (create post through the HTML form with its CSRF token)
require "net/http"
port, secs = ARGV[0].to_i, ARGV[1].to_f
def now
  Process.clock_gettime(Process::CLOCK_MONOTONIC)
end

stop = now + secs
stats = Queue.new
author_id = nil
Net::HTTP.start("127.0.0.1", port) do |h|
  r = h.get("/authors/new"); ck = r["set-cookie"].to_s.split(";").first
  tok = r.body[/name="authenticity_token" value="([^"]+)"/, 1]
  r = h.post("/authors", URI.encode_www_form("authenticity_token" => tok, "author[name]" => "Load #{Process.pid}"), { "Cookie" => ck })
  author_id = r["location"][%r{/authors/(\d+)}, 1]
end
ths = 6.times.map do |i|
  Thread.new do
    samples = []
    n = { get: 0, post: 0, bad: 0, samples: samples }
    Net::HTTP.start("127.0.0.1", port) do |h|
      r = h.get("/posts/new"); ck = r["set-cookie"].to_s.split(";").first
      tok = r.body[/name="authenticity_token" value="([^"]+)"/, 1]
      last = nil
      k = 0
      while now < stop
        k += 1
        if k % 5 == 0
          data = URI.encode_www_form("authenticity_token" => tok, "post[title]" => "t#{i}-#{k}", "post[body]" => "b", "post[author_id]" => author_id)
          start = now
          r = h.post("/posts", data, { "Cookie" => ck })
          samples << now - start if r.code == "302"
          r.code == "302" ? (n[:post] += 1; last = r["location"]) : n[:bad] += 1
          ck = (r["set-cookie"] || ck).split(";").first
        else
          path = [ "/posts", last ? URI(last).path : "/posts", "/posts/new", "/posts.json" ][k % 4]
          start = now
          r = h.get(path, { "Cookie" => ck })
          samples << now - start if r.code == "200"
          r.code == "200" ? n[:get] += 1 : n[:bad] += 1
        end
      end
    end
    stats << n
  rescue => e
    stats << { get: 0, post: 0, bad: 1, samples: [], err: e.inspect }
  end
end
ths.each(&:join)
all = Array.new(stats.size) { stats.pop }
g, p, b = %i[get post bad].map { |s| all.sum { |x| x[s] } }
# Wall time of completed HTTP round trips, including read of the response.
# Use the nearest rank over all clients. Setup and failed requests are excluded.
samples = all.flat_map { |x| x[:samples] }.sort!
unless samples.empty?
  ms = ->(q) { samples[(samples.length * q).ceil - 1] * 1000 }
  puts format("latency n=%d p50=%.2fms p95=%.2fms p99=%.2fms max=%.2fms",
              samples.size, ms.call(0.5), ms.call(0.95), ms.call(0.99), samples.last * 1000)
end
puts "load #{secs}s: GET #{g} POST #{p} bad #{b} -> #{format("%.1f", (g + p) / secs)} req/s #{all.map { |x| x[:err] }.compact.first}"
exit(b == 0 ? 0 : 1)
