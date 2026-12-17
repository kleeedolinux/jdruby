%w[C c s S l L q Q n N v V j J U w].each do |f|
  begin
    [nil].pack(f)
  rescue => e
    puts "#{f} #{e.class}: #{e.message}"
  end
end
p [1, 2].pack("C*"), [0x263a].pack("U"), [300].pack("w")
