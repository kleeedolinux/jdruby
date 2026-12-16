# ARGF.class.new(*paths) and the ARGF reading API across files (ruby/spec core/argf).
require "tmpdir"
Dir.mktmpdir do |d|
  a = File.join(d, "a"); File.write(a, "a1\na2\n")
  b = File.join(d, "b"); File.write(b, "b1\nb2\n")
  g = ARGF.class.new(a, b)
  p g.argv.map { File.basename(_1) }, g.filename == a, g.gets, g.lineno, g.pos
  g.seek(1)
  p g.gets, g.gets, g.filename == b, g.lineno
  g.rewind
  p g.lineno, g.read
  begin
    g.pos
  rescue ArgumentError => e
    p e.class
  end
  g = ARGF.class.new(a, b)
  p g.readpartial(100), g.readpartial(1), g.readpartial(100)
  begin
    g.readpartial(1)
  rescue EOFError => e
    p e.class
  end
  g = ARGF.class.new(a, b)
  p g.each_byte.first(2), g.each_codepoint.first(1), g.each_line(chomp: true).to_a
  g = ARGF.class.new(a)
  p g.read_nonblock(2), g.eof?, g.read(100)
  begin
    g.read_nonblock(1, exception: 0)
  rescue ArgumentError => e
    p e.message
  end
end
