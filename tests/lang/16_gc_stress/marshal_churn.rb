def t
  r = yield
  p r
rescue StandardError => e
  puts "#{e.class}: #{e.message}"
end
data = (1..300).map { |i| {id: i, name: "n#{i}", tags: [:a, :b, i.to_s * 3], score: i * 1.5, big: 2**70 + i} }
dumped = Marshal.dump(data)
back = Marshal.load(dumped)
t { p back == data, back.size, back.last, dumped.bytesize > 1000 }
200.times { |i| x = Marshal.load(Marshal.dump([i, "s" * (i % 7), {i => [i]}])); raise "bad" unless x[2][i] == [i] }
t { p :ok }
