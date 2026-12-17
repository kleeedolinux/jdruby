# cpx: deterministic Rails load: ONE client connection, a fixed number of requests in a
# fixed order (4 GETs: index, show, new, json; then 1 POST), so two runs do the same work.
#   ruby cpx_load.rb <port> <requests> [skip_setup]
# Prints "fixed <n>: GET g POST p bad b".
require "net/http"
port, total = ARGV[0].to_i, ARGV[1].to_i
g = p = b = 0
Net::HTTP.start("127.0.0.1", port) do |h|
  r = h.get("/authors/new"); ck = r["set-cookie"].to_s.split(";").first
  tok = r.body[/name="authenticity_token" value="([^"]+)"/, 1]
  author_id = File.exist?("#{ARGV[2]}") ? File.read(ARGV[2]).strip : nil
  unless author_id
    r = h.post("/authors", URI.encode_www_form("authenticity_token" => tok, "author[name]" => "Load fixed"), { "Cookie" => ck })
    author_id = r["location"][%r{/authors/(\d+)}, 1]
    File.write(ARGV[2], author_id) if ARGV[2]
  end
  r = h.get("/posts/new"); ck = r["set-cookie"].to_s.split(";").first
  tok = r.body[/name="authenticity_token" value="([^"]+)"/, 1]
  last = nil
  # CPX_ONLY=index|show|new|json|post: the measured phase requests one endpoint only
  only = ENV["CPX_ONLY"]
  if only && only != ""
    path = { "index" => "/posts", "show" => "/posts/1", "new" => "/posts/new", "json" => "/posts.json" }[only]
    if only == "show"
      # cpx4: /posts/1 may not exist: show the first post the index links to
      # (one setup POST if the table is empty)
      id = h.get("/posts", { "Cookie" => ck }).body[%r{href="/posts/(\d+)"}, 1]
      unless id
        r = h.post("/posts", URI.encode_www_form("authenticity_token" => tok, "post[title]" => "s", "post[body]" => "b", "post[author_id]" => author_id), { "Cookie" => ck })
        id = r["location"][%r{/posts/(\d+)}, 1]
      end
      path = "/posts/#{id}"
    end
    1.upto(total) do |k|
      if only == "post"
        r = h.post("/posts", URI.encode_www_form("authenticity_token" => tok, "post[title]" => "o-#{k}", "post[body]" => "b", "post[author_id]" => author_id), { "Cookie" => ck })
        r.code == "302" ? p += 1 : b += 1
        ck = (r["set-cookie"] || ck).split(";").first
      else
        r = h.get(path, { "Cookie" => ck })
        r.code == "200" ? g += 1 : b += 1
      end
    end
    puts "fixed #{total} #{only}: GET #{g} POST #{p} bad #{b}"
    exit(b == 0 ? 0 : 1)
  end
  1.upto(total) do |k|
    if k % 5 == 0
      r = h.post("/posts", URI.encode_www_form("authenticity_token" => tok, "post[title]" => "t-#{k}", "post[body]" => "b", "post[author_id]" => author_id), { "Cookie" => ck })
      r.code == "302" ? (p += 1; last = r["location"]) : b += 1
      ck = (r["set-cookie"] || ck).split(";").first
    else
      path = ["/posts", last ? URI(last).path : "/posts", "/posts/new", "/posts.json"][k % 4]
      r = h.get(path, { "Cookie" => ck })
      r.code == "200" ? g += 1 : b += 1
    end
  end
end
puts "fixed #{total}: GET #{g} POST #{p} bad #{b}"
exit(b == 0 ? 0 : 1)
