# IO.new / File.open mode and encoding argument rules (CRuby rb_io_extract_modeenc) and
# IO.open's ensure-close through #close (ruby/spec core/io/{new,open,for_fd}, core/file/open).
require "tmpdir"
$stderr = $stdout
Dir.mktmpdir("c6mode") do |d|
  path = File.join(d, "f")
  File.write(path, "data\n")
  fd = IO.sysopen(path, "r+")
  [
    -> { IO.new(fd, "w", mode: "w") },
    -> { IO.new(fd, "") },
    -> { IO.new(fd, "wb", binmode: true) },
    -> { IO.new(fd, "wt", textmode: true) },
    -> { IO.new(fd, "wb", textmode: false) },
    -> { IO.new(fd, "wt", binmode: false) },
    -> { IO.new(fd, "w", binmode: true, textmode: true) },
    -> { IO.new(fd, "w:utf-8", encoding: "ascii") },
    -> { IO.new(fd, "w:utf-8", external_encoding: "ascii") },
    -> { File.open(path, "rb", newline: :universal) },
    -> { IO.new(IO.sysopen(path, "r"), "w") },
  ].each do |f|
    f.call
    p :ok
  rescue ArgumentError, SystemCallError => e
    p [e.class, e.message]
  end
  m = Object.new
  def m.to_int = File::RDWR
  io = IO.new(fd, m, autoclose: false)
  p [io.closed?, io.sync]
  io = IO.new(fd, "wb", internal_encoding: "ibm866", autoclose: false)
  p io.internal_encoding
  io = IO.new(fd, encoding: "iso-8859-1:iso-8859-1", external_encoding: "utf-8", autoclose: false)
  p io.external_encoding
  e = Object.new
  def e.to_str = "utf-16le"
  io = IO.new(fd, "w", external_encoding: e, autoclose: false)
  p io.external_encoding
  IO.new(fd, autoclose: false) { :ignored }
  # IO.open/File.open call #close (dispatch) after the block; "closed stream" is ignored
  calls = []
  klass = Class.new(File) { define_method(:close) { calls << :close; super() } }
  klass.open(path) { |f| f.read(1) }
  p calls
  klass2 = Class.new(File) { def close = raise(IOError, "closed stream") }
  p(klass2.open(path) { :value })
  klass3 = Class.new(File) { def close = raise(RuntimeError, "from close") }
  begin
    klass3.open(path) { raise ArgumentError, "from block" }
  rescue => x
    p [x.class, x.message]
  end
end
