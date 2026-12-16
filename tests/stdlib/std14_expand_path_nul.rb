# File.expand_path / File.join / absolute_path raise ArgumentError on a NUL byte
[
  -> { File.expand_path("/tmp/a\0b") },
  -> { File.expand_path("a\0b", "/tmp") },
  -> { File.expand_path("a", "/tm\0p") },
  -> { File.absolute_path("a\0b") },
  -> { File.join("a", "b\0c") },
  -> { File.basename("a\0b") },
  -> { File.dirname("a\0b") },
  -> { File.extname("a\0b.rb") },
  -> { File.exist?("a\0b") },
].each_with_index do |f, i|
  begin
    p [i, f.call]
  rescue ArgumentError => e
    p [i, e.class, e.message]
  end
end
