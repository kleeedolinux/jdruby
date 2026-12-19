# frozen_string_literal: true
# ARGF for jdruby (autoloaded by misc.rs): the concatenation of the files named in ARGV,
# or $stdin when ARGV is empty (CRuby io.c argf_*). Reading API: gets/readline(s)/
# each_line/each_char/each_byte/each_codepoint/getc/getbyte/readchar/readbyte/read/
# readpartial/read_nonblock, positioning (pos/tell/pos=/seek/rewind/eof?), file/filename/
# lineno/skip/close/closed?/argv/to_io/fileno/binmode/set_encoding and in-place editing.
class ARGFClass
  include Enumerable

  # ARGF.class.new(*paths); the global ARGF reads ARGV itself
  def initialize(*argv)
    @argv = argv
    @file = nil
    @filename = "-"
    @lineno = 0
    @binmode = false
    @ext = nil
    @int = nil
    @started = false
    @last_file = nil
    @inplace = nil
    @edit = nil
  end

  attr_reader :argv

  def lineno = @lineno
  def lineno=(n)
    @lineno = n
    $. = n
  end

  def to_s = "ARGF"
  alias inspect to_s

  def filename
    next_file
    @filename
  end
  alias path filename

  def file
    next_file || @last_file || $stdin
  end

  def to_io
    next_file
    raise IOError, "closed stream" if @file.nil? || @file.closed?
    @file
  end

  def fileno
    raise ArgumentError, "no stream" if closed_stream?
    to_io.fileno
  end
  alias to_i fileno

  def binmode
    @binmode = true
    @file&.binmode
    self
  end
  def binmode? = @binmode

  def external_encoding
    next_file
    return @ext if @ext
    return @file.external_encoding if @file && !@file.closed?
    Encoding.default_external
  end

  def internal_encoding
    next_file
    return @int if @ext
    return @file.internal_encoding if @file && !@file.closed?
    Encoding.default_internal
  end

  def set_encoding(*args, **kw)
    next_file
    raise ArgumentError, "no stream to set encoding" if @file.nil?
    @file.set_encoding(*args, **kw)
    @ext = @file.external_encoding
    @int = @file.internal_encoding
    self
  end

  def next_file
    # Externally closing the current file does not advance ARGV.
    return @file if @file
    if @argv.empty?
      if !@started
        @started = true
        @file = $stdin
        @filename = "-"
        warn "Can't do inplace edit for stdio" if @inplace
      end
      return @file
    end
    @started = true
    loop do
      name = File.path(@argv.shift)
      if name == "-" && @inplace
        warn "Can't do inplace edit for stdio; skipping"
        return nil if @argv.empty?
        next
      end
      return open_input(name)
    end
  end
  private :next_file

  def open_input(name)
    @filename = name
    @file = name == "-" ? $stdin : File.open(name, @binmode ? "rb" : "r")
    @file.set_encoding(@ext, @int) if @ext && @file.respond_to?(:set_encoding)
    begin_edit(name) if @inplace
    @file
  rescue Exception
    @file.close if @file && @file != $stdin && !io_closed?(@file)
    @file = nil
    raise
  end
  private :open_input

  # no current stream left (every file read and closed)
  def closed_stream?
    next_file.nil?
  end
  private :closed_stream?

  # current file finished: is there another one to move to?
  def more_files? = !@argv.empty?
  private :more_files?

  # the current file hit EOF: close it (not $stdin) like CRuby argf_close; true when
  # another file follows
  def advance
    more = more_files?
    if @file && @file != $stdin
      begin
        finish_edit(true) if @edit
      ensure
        @file.close unless io_closed?(@file)
        @last_file = @file
        @file = nil
      end
    elsif more
      @file = nil
    end
    more
  end
  private :advance

  def io_closed?(f) = f.respond_to?(:closed?) ? f.closed? : false
  private :io_closed?

  def skip
    advance if @file
    self
  end

  def close
    advance if next_file
    @lineno = 0
    self
  end

  def closed?
    next_file
    @file.nil? || io_closed?(@file)
  end

  def eof?
    raise IOError, "stream is closed" if closed_stream?
    f = next_file
    f.eof?
  end
  alias eof eof?

  def pos
    raise ArgumentError, "no stream to tell" if closed_stream?
    @file.pos
  end
  alias tell pos

  def pos=(n)
    raise ArgumentError, "no stream to set position" if closed_stream?
    @file.pos = n
  end

  def seek(*args)
    raise ArgumentError, "wrong number of arguments (given 0, expected 1..2)" if args.empty?
    raise ArgumentError, "no stream to seek" if closed_stream?
    @file.seek(*args)
  end

  def rewind
    raise ArgumentError, "no stream to rewind" if closed_stream?
    r = @file.rewind
    @lineno = 0
    $. = 0
    r
  end

  def read_next_line(*args, **kw)
    loop do
      f = next_file
      return nil unless f
      line = f.gets(*args, **kw)
      if line
        @lineno += 1
        $. = @lineno
        return line
      end
      return nil unless advance
    end
  end
  private :read_next_line

  # $stdin replaced by a non-IO object: delegate to its public method
  def stdin_object?
    f = next_file
    f && f.equal?($stdin) && !f.is_a?(IO)
  end
  private :stdin_object?

  def read_required_line(*args, **kw)
    return $stdin.public_send(:readline, *args, **kw) if stdin_object?
    read_next_line(*args, **kw)
  end
  private :read_required_line
  IO.send(:__install_argf, self)

  def each_line(*args, **kw)
    return to_enum(:each_line, *args, **kw) unless block_given?
    if stdin_object?
      $stdin.public_send(:each_line, *args, **kw) { |l| yield l }
      return self
    end
    while (l = gets(*args, **kw))
      yield l
    end
    self
  end
  alias each each_line

  def readlines(*args, **kw)
    return $stdin.public_send(:readlines, *args, **kw) if stdin_object?
    out = []
    while (l = gets(*args, **kw))
      out << l
    end
    out
  end
  alias to_a readlines

  def read(len = nil, buf = nil)
    raise ArgumentError, "negative length #{len} given" if len && len < 0
    out = (+"").force_encoding(len ? Encoding::BINARY : external_encoding)
    loop do
      f = next_file
      break unless f
      chunk = len ? f.read(len - out.bytesize) : f.read
      if chunk
        out.force_encoding(chunk.encoding) if out.empty? && !len
        out << chunk
      end
      break if len && out.bytesize >= len
      break unless advance
    end
    res = len && len > 0 && out.empty? ? nil : out
    if buf
      buf.replace(res || "")
      return res && buf
    end
    res
  end

  def readpartial(maxlen = (no = true; nil), buf = nil)
    raise ArgumentError, "wrong number of arguments (given 0, expected 1..2)" if no
    nonblock_read(maxlen, buf, :readpartial, true)
  end

  def read_nonblock(maxlen, buf = nil, exception: true)
    raise ArgumentError, "expected true or false as exception: #{exception.inspect}" unless exception == true || exception == false
    nonblock_read(maxlen, buf, :read_nonblock, exception)
  end

  def nonblock_read(maxlen, buf, meth, exception)
    f = next_file
    unless f
      buf&.replace("")
      raise EOFError, "end of file reached" if exception
      return nil
    end
    r = meth == :readpartial ? f.readpartial(maxlen, buf) : f.read_nonblock(maxlen, buf, exception: exception)
    if r.nil? && !exception
      raise EOFError, "end of file reached" unless more_files?
      skip
      return (buf ? buf.replace("") : +"")
    end
    r
  rescue EOFError
    buf&.replace("")
    raise unless more_files?
    skip
    buf ? buf : +""
  end
  private :nonblock_read

  def getc
    loop do
      f = next_file
      return nil unless f
      c = f.getc
      return c if c
      return nil unless advance
    end
  end

  def getbyte
    loop do
      f = next_file
      return nil unless f
      c = f.getbyte
      return c if c
      return nil unless advance
    end
  end

  def readchar = getc || raise(EOFError, "end of file reached")
  def readbyte = getbyte || raise(EOFError, "end of file reached")

  def each_char
    return to_enum(:each_char) unless block_given?
    while (c = getc)
      yield c
    end
    self
  end

  def each_byte
    return to_enum(:each_byte) unless block_given?
    while (c = getbyte)
      yield c
    end
    self
  end

  def each_codepoint
    return to_enum(:each_codepoint) unless block_given?
    while (c = getc)
      yield c.ord
    end
    self
  end

  def to_write_io
    raise IOError, "not opened for writing" unless @file
    @edit ? @edit[0] : @file
  end
  def write(*a) = to_write_io.write(*a)
  def print(*a) = $stdout.print(*a)
  def puts(*a) = $stdout.puts(*a)
  def printf(*a) = $stdout.printf(*a)
  def putc(c) = $stdout.putc(c)

  def inplace_mode = @inplace&.dup
  def inplace_mode=(suffix)
    if suffix
      suffix = String.try_convert(suffix) || raise(TypeError, "no implicit conversion into String")
      raise ArgumentError, "string contains null byte" if suffix.include?("\0")
      @inplace = suffix.dup.freeze
    else
      @inplace = nil
    end
    self
  end

  # Keep the original intact until the complete replacement has been written.
  # A sibling file permits an atomic rename even for paths on other mounts.
  def begin_edit(name)
    stat = @file.stat
    raise IOError, "cannot edit a non-regular file" unless stat.file?
    dir = File.realpath(File.dirname(name).b).b
    path = File.join(dir, File.basename(name).b)
    entry = File.lstat(path)
    candidate = nil
    output = nil
    loop do
      candidate = File.join(dir, ".jdruby-edit-#{Process.pid}-#{rand(1 << 60)}")
      begin
        output = File.open(candidate, "wx", 0o600)
        break
      rescue Errno::EEXIST
        next
      end
    end
    begin
      created = output.stat
      output.binmode if @binmode || ($stdout.respond_to?(:binmode?) && $stdout.binmode?)
      unless @edit_cleanup
        at_exit { finish_edit(false) if @edit }
        @edit_cleanup = true
      end
      @edit = [output, candidate, path, stat, $stdout, @inplace.b, Process.pid, entry, created]
      $stdout = output
    rescue Exception
      @edit = nil
      begin
        output.close
      ensure
        remove_edit_file(candidate, created) if created
      end
      raise
    end
  end
  private :begin_edit

  def edit_entry?(path, expected)
    current = File.lstat(path)
    current.dev == expected.dev && current.ino == expected.ino
  rescue Errno::ENOENT
    false
  end
  private :edit_entry?

  # Only remove directory entries created by this edit. A name may have
  # been replaced or reused by another process before cleanup.
  def remove_edit_file(path, expected)
    File.unlink(path) if edit_entry?(path, expected)
  rescue Errno::ENOENT
    nil
  end
  private :remove_edit_file

  def finish_edit(commit)
    output, temp, path, stat, previous, suffix, pid, entry, created = @edit
    @edit = nil
    return if pid != Process.pid
    begin
      begin
        output.flush if commit
      ensure
        $stdout = previous if $stdout.equal?(output)
      end
      return unless commit
      written = output.stat
      unless written.dev == created.dev && written.ino == created.ino &&
             written.nlink == 1 && edit_entry?(temp, created)
        raise IOError, "output changed during in-place edit"
      end
      output.chown(stat.uid, stat.gid) if created.uid != stat.uid || created.gid != stat.gid
      output.chmod(stat.mode & 0o777)
      output.fsync
      output.close
      current = File.stat(path)
      unless edit_entry?(path, entry) && current.dev == stat.dev && current.ino == stat.ino &&
             current.size == stat.size && current.mtime == stat.mtime && current.ctime == stat.ctime
        raise IOError, "input changed during in-place edit"
      end
      unless suffix.empty?
        backup = temp + ".bak"
        File.link(path, backup)
        begin
          raise IOError, "input changed during in-place edit" unless edit_entry?(backup, entry)
          File.rename(backup, path + suffix)
        ensure
          remove_edit_file(backup, entry)
        end
      end
      raise IOError, "input changed during in-place edit" unless edit_entry?(path, entry)
      raise IOError, "output changed during in-place edit" unless edit_entry?(temp, created)
      File.rename(temp, path)
      temp = nil
    ensure
      begin
        output.close unless output.closed?
      ensure
        remove_edit_file(temp, created) if temp
      end
    end
  end
  private :finish_edit
end
ARGF = ARGFClass.new
ARGF.instance_variable_set(:@argv, ARGV)
# CRuby: the class is anonymous and named "ARGF.class" (no ARGFClass constant)
class << ARGFClass
  def name = "ARGF.class"
  def to_s = "ARGF.class"
  def inspect = "ARGF.class"
end
Object.send(:remove_const, :ARGFClass)
