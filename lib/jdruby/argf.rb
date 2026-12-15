# frozen_string_literal: true
# ARGF for jdruby (autoloaded by misc.rs): the concatenation of the files named in ARGV,
# or $stdin when ARGV is empty. Covers the reading API (gets/read/each_line/readlines/
# eof?/file/filename/lineno/skip/close/argv/to_io/binmode); in-place editing is not
# supported.
class ARGFClass
  include Enumerable

  def initialize(argv = ARGV)
    @argv = argv
    @file = nil
    @filename = "-"
    @lineno = 0
    @last_lineno = 0
    @binmode = false
  end

  attr_reader :argv
  attr_accessor :lineno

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
  alias to_io file

  def fileno = file.fileno
  alias to_i fileno

  def binmode
    @binmode = true
    @file&.binmode
    self
  end
  def binmode? = @binmode

  def next_file
    return @file if @file && !@file.closed?
    if @argv.empty?
      if @file.nil?
        @file = $stdin
        @filename = "-"
      end
      return @file
    end
    name = @argv.shift
    @filename = name
    @file = name == "-" ? $stdin : File.open(name, @binmode ? "rb" : "r")
  end
  private :next_file

  def skip
    @file.close if @file && @file != $stdin && !@file.closed?
    @file = nil if @file != $stdin
    self
  end

  def close
    skip
    self
  end
  def closed? = @file.nil? || @file.closed?

  def eof?
    f = next_file
    f.nil? || f.eof?
  end
  alias eof eof?

  def gets(*args)
    loop do
      f = next_file
      line = f&.gets(*args)
      if line
        @lineno += 1
        $. = @lineno
        return line
      end
      return nil if @file == $stdin || @argv.empty? && (@file.nil? || @file.eof?)
      skip
    end
  end

  def readline(*args) = gets(*args) || raise(EOFError, "end of file reached")

  def each_line(*args)
    return to_enum(:each_line, *args) unless block_given?
    while (l = gets(*args))
      yield l
    end
    self
  end
  alias each each_line

  def readlines(*args) = each_line(*args).to_a
  alias to_a readlines

  def read(len = nil, buf = nil)
    out = +""
    loop do
      f = next_file
      break unless f
      chunk = len ? f.read(len - out.bytesize) : f.read
      out << chunk if chunk
      break if len && out.bytesize >= len
      break if f == $stdin || @argv.empty?
      skip
    end
    buf ? buf.replace(out) : (len && out.empty? ? nil : out)
  end

  def getc
    loop do
      c = next_file&.getc
      return c if c
      return nil if @file == $stdin || @argv.empty?
      skip
    end
  end
  def getbyte = (c = getc) && c.ord
  def readchar = getc || raise(EOFError, "end of file reached")
  def each_char(&b) = (block_given? ? (while (c = getc); yield c; end; self) : to_enum(:each_char))
  def write(*a) = $stdout.write(*a)
  def print(*a) = $stdout.print(*a)
  def puts(*a) = $stdout.puts(*a)
end
ARGF = ARGFClass.new
