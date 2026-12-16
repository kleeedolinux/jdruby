# frozen_string_literal: true
# ARGF for jdruby (autoloaded by misc.rs): the concatenation of the files named in ARGV,
# or $stdin when ARGV is empty (CRuby io.c argf_*). Reading API: gets/readline(s)/
# each_line/each_char/each_byte/each_codepoint/getc/getbyte/readchar/readbyte/read/
# readpartial/read_nonblock, positioning (pos/tell/pos=/seek/rewind/eof?), file/filename/
# lineno/skip/close/closed?/argv/to_io/fileno/binmode/set_encoding. In-place editing (-i)
# is not supported.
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
    next_file
    @file || $stdin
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
    return @file if @file && !io_closed?(@file)
    if @argv.empty?
      if !@started
        @started = true
        @file = $stdin
        @filename = "-"
      end
      return @file && !io_closed?(@file) ? @file : nil
    end
    @started = true
    name = @argv.shift
    @filename = name
    @file = name == "-" ? $stdin : File.open(name, @binmode ? "rb" : "r")
    @file.set_encoding(@ext, @int) if @ext && @file.respond_to?(:set_encoding)
    @file
  end
  private :next_file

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
      @file.close unless io_closed?(@file)
      @file = nil
    elsif more
      @file = nil
    end
    more
  end
  private :advance

  def io_closed?(f) = f.respond_to?(:closed?) ? f.closed? : false
  private :io_closed?

  def skip
    if @file && !@file.closed?
      @file.close unless @file == $stdin
      @file = nil if @file != $stdin || more_files?
    end
    self
  end

  def close
    f = next_file
    if f
      f.close unless f == $stdin
      @file = nil unless f == $stdin
      @file = nil if f == $stdin && more_files?
    end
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

  def gets(*args, **kw)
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

  # $stdin replaced by a non-IO object: delegate to its public method
  def stdin_object?
    f = next_file
    f && f.equal?($stdin) && !f.is_a?(IO)
  end
  private :stdin_object?

  def readline(*args, **kw)
    return $stdin.public_send(:readline, *args, **kw) if stdin_object?
    raise EOFError, "end of file reached" if closed_stream?
    gets(*args, **kw) || raise(EOFError, "end of file reached")
  end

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

  def write(*a) = $stdout.write(*a)
  def print(*a) = $stdout.print(*a)
  def puts(*a) = $stdout.puts(*a)
  def printf(*a) = $stdout.printf(*a)
  def putc(c) = $stdout.putc(c)

  def inplace_mode = nil
  def inplace_mode=(_v); end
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
