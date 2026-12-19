# Directory streams, path encodings and descriptor metadata.
require "tmpdir"

def outcome
  yield
rescue StandardError => error
  error.class
end

class DirectoryRoundTrip < Dir
  def _dump_data = path
  def _load_data(saved) = initialize(saved)
end

Dir.mktmpdir do |base|
  path = File.join(base, "one")
  File.write(path, "abc")
  File.write(File.join(base, "two"), "def")
  DirectoryRoundTrip.open(base) do |dir|
    copy = Marshal.load(Marshal.dump(dir))
    p [copy.class, copy.path == base, copy.entries.sort == dir.entries.sort]
    copy.close
  end
  Dir.open(base) do |dir|
    dir.read
    p [dir.each.to_a.sort, dir.each_child.to_a.sort, dir.each_child.to_a.sort]
    p [dir.to_path == base, dir.fileno.is_a?(Integer), dir.rewind.equal?(dir)]
    p dir.chdir { Dir.pwd == base }
  end
  p [Dir.empty?(base), outcome { Dir.empty?(File.join(base, "missing")) }]
  p Dir.children(base, encoding: Encoding::BINARY).map { |s| s.encoding.name }

  File.open(base) do |dir|
    obj = Object.new
    obj.define_singleton_method(:to_io) { dir }
    p [File.directory?(obj), FileTest.directory?(obj)]
  end
  File.open(path.dup.force_encoding("EUC-JP")) do |file|
    p [file.to_path.encoding.name, file.to_path.equal?(file.to_path)]
    p [outcome { file.truncate(1) }, file.size]
    p %w[rdev blksize blocks atime mtime ctime].all? { |name| file.stat.inspect.include?("#{name}=") }
  end
  p [FileTest.method(:zero?) == FileTest.method(:empty?), FileTest.zero?(path)]
  group = (Process.groups - [Process.egid]).first || Process.egid
  File.chown(nil, group, path)
  p [File.grpowned?(path), File.stat(path).grpowned?, FileTest.grpowned?(path)]
  missing = base.b + "/missing-\xE3E4".b
  begin
    File.stat(missing)
  rescue SystemCallError => error
    p [error.class, error.message.include?(missing)]
  end

  sub = File.join(base, "sub")
  Dir.mkdir(sub)
  File.write(File.join(sub, ".dot"), "")
  File.write(File.join(sub, "item"), "")
  p Dir.glob("**/**", File::FNM_DOTMATCH, base: base).sort
  p Dir.glob("**/", base: base).sort
  p Dir.glob("sub//**/item", base: base)
  p Dir.glob("**/.*", File::FNM_DOTMATCH, base: base).sort
  p outcome { Dir.glob("*", foo: base) }
  p File.fnmatch("abc[de", "abc[de")
  p [File.fnmatch("a[\u00E0-\u00FF]", "a\u00E9"), File.fnmatch("?", "\u00E9"),
     File.fnmatch("?".b, "\u00E9".b), File.fnmatch("??".b, "\u00E9".b),
     File.fnmatch("?".encode("EUC-JP"), "\u3042".encode("EUC-JP"))]
  p [File.fnmatch("**/foo", "a/b/c/foo", File::FNM_PATHNAME),
     File.fnmatch("**/foo", "a/.b/c/foo", File::FNM_PATHNAME)]
  p [File.fnmatch("{", "{", File::FNM_EXTGLOB), File.fnmatch("*\\", "abc"),
     File.fnmatch("\\{a,b}", "\\a", File::FNM_EXTGLOB | File::FNM_NOESCAPE),
     File.fnmatch("\u30BD{a,b}".encode("Shift_JIS"), "\u30BDb".encode("Shift_JIS"), File::FNM_EXTGLOB)]
  p [File.basename("a-b-c", "-*"), File.dirname("/a/b", 100000000)]
  # A non-UTF-8 name and the spelling produced by lossy UTF-8 decoding
  # designate distinct POSIX files. Keep them distinct across mutations.
  raw_dir = base.b + "/d\xff".b
  Dir.mkdir(raw_dir)
  begin
    p [Dir.exist?(raw_dir), Dir.empty?(raw_dir), Dir.chdir(raw_dir) { Dir.pwd.b == raw_dir }]
    raw_path = File.join(raw_dir, "a-\xfe.txt".b)
    utf_path = File.join(raw_dir, "a-\uFFFD.txt".b)
    File.binwrite(raw_path, "first")
    File.write(utf_path, "other")
    p Dir.glob("a-*.txt".b, base: raw_dir).map(&:bytes)
    p Dir.glob("a-?.txt".b, base: raw_dir).map(&:bytes)
    p Dir.glob(raw_path, base: "/definitely/missing").map { |p| p == raw_path }
    p Dir.glob("*".b, base: raw_dir, sort: false) == Dir.children(raw_dir, encoding: Encoding::BINARY)
    p [File.path(raw_path).bytes == raw_path.bytes, File.basename(raw_path, ".*").bytes,
       File.dirname(raw_path) == raw_dir, File.extname(raw_path), File.split(raw_path).first == raw_dir]
    p [File.read(raw_path), File.binread(utf_path), File.readable?(raw_path), File.fnmatch("*.txt", raw_path)]
    extra = raw_path + ".copy"
    p [IO.copy_stream(raw_path, extra), File.read(extra)]
    File.truncate(extra, 2)
    File.rename(extra, raw_path)
    File.link(raw_path, extra)
    p [File.identical?(raw_path, extra), File.read(extra), File.read(utf_path)]
    File.unlink(extra)
    File.symlink(raw_path, extra)
    p [File.readlink(extra).b == raw_path.b, File.read(extra), Dir.empty?(raw_dir)]
    File.unlink(extra, raw_path, utf_path)
  ensure
    Dir.rmdir(raw_dir) if Dir.empty?(raw_dir)
  end
  raw = "\xDE\xAD\xBE\xAF".b
  resolved = File.expand_path(raw, "/")
  p [resolved.bytes, resolved.encoding.name]
  p File.realpath("../", path) == base
  link = File.join(sub, "link")
  File.symlink("../missing", link)
  p File.realdirpath(link) == File.join(base, "missing")
  p outcome { File.realpath(link) }
  File.unlink(link)
  File.symlink("link", link)
  p outcome { File.realdirpath(link) }
  File.unlink(link)
  begin
    File.open(path) do |f|
      p [File.birthtime(path) == f.birthtime, f.birthtime == f.stat.birthtime]
    end
  rescue NotImplementedError
    p :no_birthtime
  end
end
