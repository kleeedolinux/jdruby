# frozen_string_literal: true
# The syslog gem's C extension (syslog_ext, ext/syslog/syslog.c) for jdruby: loaded by the
# builtin feature "syslog_ext" (jdruby-core misc.rs), which defines the JDSyslog natives
# (openlog/syslog/closelog/setlogmask). Constants are glibc's <syslog.h> values.
module Syslog
  VERSION = "0.3.0"

  module Option
    LOG_PID = 0x01
    LOG_CONS = 0x02
    LOG_ODELAY = 0x04
    LOG_NDELAY = 0x08
    LOG_NOWAIT = 0x10
    LOG_PERROR = 0x20
  end

  module Facility
    LOG_KERN = 0 << 3
    LOG_USER = 1 << 3
    LOG_MAIL = 2 << 3
    LOG_DAEMON = 3 << 3
    LOG_AUTH = 4 << 3
    LOG_SYSLOG = 5 << 3
    LOG_LPR = 6 << 3
    LOG_NEWS = 7 << 3
    LOG_UUCP = 8 << 3
    LOG_CRON = 9 << 3
    LOG_AUTHPRIV = 10 << 3
    LOG_FTP = 11 << 3
    LOG_LOCAL0 = 16 << 3
    LOG_LOCAL1 = 17 << 3
    LOG_LOCAL2 = 18 << 3
    LOG_LOCAL3 = 19 << 3
    LOG_LOCAL4 = 20 << 3
    LOG_LOCAL5 = 21 << 3
    LOG_LOCAL6 = 22 << 3
    LOG_LOCAL7 = 23 << 3
  end

  module Level
    LOG_EMERG = 0
    LOG_ALERT = 1
    LOG_CRIT = 2
    LOG_ERR = 3
    LOG_WARNING = 4
    LOG_NOTICE = 5
    LOG_INFO = 6
    LOG_DEBUG = 7
  end

  module Macros
    def LOG_MASK(pri) = 1 << Integer(pri)
    def LOG_UPTO(pri) = (1 << (Integer(pri) + 1)) - 1

    def self.included(target)
      target.extend(Macros)
      self
    end
  end

  module Constants
    include Option
    include Facility
    include Level
    include Macros

    def self.included(target)
      target.extend(Macros)
      self
    end
  end
  include Constants

  @opened = false
  @ident = @options = @facility = @mask = nil

  module_function

  def open(ident = nil, options = nil, facility = nil)
    raise RuntimeError, "syslog already open" if @opened
    ident = $0 if ident.nil?
    ident = String.try_convert(ident) || raise(TypeError, "no implicit conversion of #{ident.class} into String")
    raise ArgumentError, "string contains null byte" if ident.include?("\0")
    @ident = ident.dup
    @options = options.nil? ? Option::LOG_PID | Option::LOG_CONS : Integer(options)
    @facility = facility.nil? ? Facility::LOG_USER : Integer(facility)
    JDSyslog.openlog(@ident, @options, @facility)
    @opened = true
    @mask = JDSyslog.setlogmask(0)
    JDSyslog.setlogmask(@mask)
    if block_given?
      begin
        yield self
      ensure
        close
      end
    end
    self
  end

  def open!(*args, &block)
    close
    open(*args, &block)
  end
  alias reopen open!
  class << self
    alias reopen open!
  end

  def opened? = @opened
  def ident = @opened ? @ident.dup : nil
  def options = @opened ? @options : nil
  def facility = @opened ? @facility : nil
  def mask = @opened ? @mask : nil

  def mask=(m)
    raise RuntimeError, "must open syslog before setting log mask" unless @opened
    value = Integer.try_convert(m) || raise(TypeError, "no implicit conversion of #{m.class} into Integer")
    raise RangeError, "integer out of range for int" unless (-2**31...2**31).cover?(value)
    JDSyslog.setlogmask(value)
    @mask = value
    m
  end

  def close
    raise RuntimeError, "syslog not opened" unless @opened
    JDSyslog.closelog
    @ident = @options = @facility = @mask = nil
    @opened = false
    nil
  end

  def __write(pri, args)
    raise ArgumentError, "no log message supplied" if args.empty?
    raise RuntimeError, "must open syslog before write" unless @opened
    JDSyslog.syslog(pri, format(*args))
  end

  def log(pri, *args)
    raise ArgumentError, "wrong number of arguments (given #{args.size + 1}, expected 2+)" if args.empty?
    raise TypeError, "type mismatch: #{pri.class} given" unless pri.is_a?(Integer)
    __write(pri, args)
    self
  end

  { emerg: 0, alert: 1, crit: 2, err: 3, warning: 4, notice: 5, info: 6, debug: 7 }.each do |name, pri|
    define_method(name) do |*args|
      __write(pri, args)
      self
    end
    module_function name
  end

  def instance = self
  private_class_method :__write

  def self.inspect
    return "<##{self}: opened=false>" unless @opened
    "<##{self}: opened=true, ident=\"#{@ident}\", options=#{@options}, facility=#{@facility}, mask=#{@mask}>"
  end
end
