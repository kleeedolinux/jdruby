require "tmpdir"
require "rbconfig"

Dir.mktmpdir do |dir|
  paths = %w[one two].map { |name| File.join(dir, name) }
  paths.each { |path| File.write(path, "first\nsecond\n") }

  input = ARGF.class.new(*paths)
  p [input.gets(chomp: true), $_, input.readline, $_]
  p [input.readline, $_, input.file.path == paths.last]
  p [input.read, input.file.path == paths.last, input.file.closed?]

  input = ARGF.class.new(*paths)
  input.file.close
  p [input.closed?, input.filename == paths.first]
  input.skip
  p [input.closed?, input.filename == paths.last]
  input.close

  saved_stdin = $stdin
  begin
    $stdin = Object.new
    def $stdin.readlines(*args, **kw) = [args, kw]
    p ARGF.class.new.readlines("-", 2, chomp: true)
  ensure
    $stdin = saved_stdin
  end

  program = "while line = ARGF.gets; print line.upcase; end"
  IO.popen([RbConfig.ruby, "-i.orig", "-e", program, *paths], &:read)
  p [$?.success?, paths.map { |path| [File.read(path), File.read(path + ".orig")] }]
  IO.popen([RbConfig.ruby, "-pi", "-e", "$_.downcase!", *paths], &:read)
  p [$?.success?, paths.map { |path| File.read(path) }]

  raw = dir.b + "/raw-\xFE".b
  other = dir + "/raw-\uFFFD"
  File.binwrite(raw, "old\n")
  File.write(other, "untouched")
  previous_out = $stdout
  begin
    input = ARGF.class.new(raw)
    input.inplace_mode = ".orig"
    while line = input.gets
      input.write(line.upcase)
    end
    $stdout.flush unless $stdout.closed?
  ensure
    $stdout = previous_out
  end
  p [File.binread(raw), File.binread(raw + ".orig"), File.read(other)]
  File.unlink(raw, raw + ".orig")
end

previous = ENV.to_hash
begin
  key = "COMPAT13_\xE9".b
  ENV.store(key, "value")
  p [ENV[key], ENV[key.dup.force_encoding("ISO-8859-1")], ENV.rehash]
  begin
    ENV.update({ "COMPAT13_FIRST" => "ok", "COMPAT13_SECOND" => Object.new })
  rescue TypeError => error
    p [error.class, ENV["COMPAT13_FIRST"]]
  end
ensure
  ENV.replace(previous)
end

p [Signal.respond_to?(:trap), Kernel.private_method_defined?(:trap)]
