# frozen_string_literal: true
# io/console for jdruby (CRuby's is a C extension). Terminal modes go through stty(1) on
# the controlling terminal; sizes come from `stty size`, then $LINES/$COLUMNS, then 25x80.
class IO
  def self.console(*args)
    @jd_console = nil if args.first == :close
    return nil if args.first == :close
    @jd_console ||= begin
      File.open("/dev/tty", "r+")
    rescue SystemCallError
      nil
    end
  end

  def self.default_console_size = [(ENV["LINES"] || 25).to_i, (ENV["COLUMNS"] || 80).to_i]

  def jd_stty(*args)
    return nil unless tty?
    out = IO.popen(["stty", *args], in: self, err: File::NULL, &:read)
    $?.success? ? out : nil
  rescue SystemCallError
    nil
  end
  private :jd_stty

  def winsize
    s = jd_stty("size")
    return s.split.map(&:to_i) if s && s =~ /\A\d+ \d+/
    raise Errno::ENOTTY, inspect unless tty?
    IO.default_console_size
  end

  def winsize=(size)
    rows, cols = size
    jd_stty("rows", rows.to_s, "cols", cols.to_s)
    size
  end

  def jd_with_mode(*on)
    saved = jd_stty("-g")
    jd_stty(*on) if saved
    yield self
  ensure
    jd_stty(saved.chomp) if saved
  end
  private :jd_with_mode

  def raw(min: nil, time: nil, intr: nil, &b) = jd_with_mode("raw", "-echo", &b)
  def raw!(*) = (jd_stty("raw", "-echo"); self)
  def cooked(&b) = jd_with_mode("-raw", &b)
  def cooked! = (jd_stty("-raw"); self)
  def noecho(&b) = jd_with_mode("-echo", &b)
  def echo=(on)
    jd_stty(on ? "echo" : "-echo")
    on
  end
  def echo? = !(jd_stty("-a").to_s =~ /(^|\s)-echo(\s|$)/)
  def console_mode = jd_stty("-g")
  def console_mode=(m)
    jd_stty(m.to_s.chomp)
    m
  end
  def getch(min: nil, time: nil, intr: nil) = raw { getc }
  def getpass(prompt = nil)
    $stderr.print(prompt) if prompt
    s = noecho { gets }
    $stderr.puts
    s&.chomp
  end
  def iflush = self
  def oflush = self
  def ioflush = self
  def beep = (write("\a"); self)
  def cursor = [0, 0]
  def cursor=(pos)
    write("\e[#{pos[0] + 1};#{pos[1] + 1}H")
    pos
  end
  def goto(row, col) = (write("\e[#{row + 1};#{col + 1}H"); self)
  def erase_line(mode = 0) = (write("\e[#{mode}K"); self)
  def erase_screen(mode = 0) = (write("\e[#{mode}J"); self)
  def clear_screen = (write("\e[H\e[2J"); self)
end
