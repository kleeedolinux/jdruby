# Memory probe: N objects of one shape kept live; prints nothing but RSS via /proc.
n = (ENV["N"] || "1000000").to_i
shape = ENV["SHAPE"] || "hash"
keep = []
i = 0
while i < n
  keep << case shape
          when "hash" then { id: i, name: i, list: i }
          when "ary4" then [i, i, i, i]
          when "str" then "str#{i}-" * 6
          when "node" then Struct
          when "unit"
            s = "str#{i}-" * 6
            a = [i, i + 1, [i, s], [i * 2]]
            { id: i, name: s, list: a }
          else Object.new
          end
  i += 1
end
rss = File.read("/proc/self/status")[/VmRSS:\s+(\d+)/, 1].to_i / 1024
puts "shape=#{shape} n=#{n} rss_mb=#{rss}"
