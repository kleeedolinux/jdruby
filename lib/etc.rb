# frozen_string_literal: true
# Etc for jdruby (CRuby's ext/etc is C). Implemented over /etc/passwd, /etc/group,
# /proc and /sys (linux only): enough for the users of Etc in the stdlib and in gems
# (minitest, rubygems, fileutils, parallel tests, puma, bundler).
module Etc
  VERSION = "1.4.6"

  Passwd = Struct.new(:name, :passwd, :uid, :gid, :gecos, :dir, :shell) do
    def self.each(&blk) = Etc.passwd(&blk)
  end
  Group = Struct.new(:name, :passwd, :gid, :mem) do
    def self.each(&blk) = Etc.group(&blk)
  end

  SC_ARG_MAX = 0
  SC_CHILD_MAX = 1
  SC_CLK_TCK = 2
  SC_NGROUPS_MAX = 3
  SC_OPEN_MAX = 4
  SC_PAGESIZE = SC_PAGE_SIZE = 30
  SC_NPROCESSORS_CONF = 83
  SC_NPROCESSORS_ONLN = 84
  SC_PHYS_PAGES = 85
  SC_STREAM_MAX = 5
  SC_TZNAME_MAX = 6
  SC_VERSION = 29
  SC_RE_DUP_MAX = 44
  SC_LINE_MAX = 43
  SC_IOV_MAX = 60
  SC_LOGIN_NAME_MAX = 71
  SC_TTY_NAME_MAX = 72
  SC_SYMLOOP_MAX = 173
  SC_HOST_NAME_MAX = 180
  # glibc x86_64-linux constant answers (sysconf(3)); nil = no limit (CRuby returns nil)
  SYSCONF_FIXED = { SC_STREAM_MAX => 16, SC_TZNAME_MAX => nil, SC_VERSION => 200_809, SC_RE_DUP_MAX => 32_767,
                    SC_LINE_MAX => 2048, SC_IOV_MAX => 1024, SC_LOGIN_NAME_MAX => 256, SC_TTY_NAME_MAX => 32,
                    SC_SYMLOOP_MAX => nil, SC_HOST_NAME_MAX => 64 }.freeze
  private_constant :SYSCONF_FIXED
  PC_NAME_MAX = 3
  PC_PATH_MAX = 4
  PC_PIPE_BUF = 5
  CS_PATH = 0

  module_function

  def __lines(path)
    File.readlines(path, chomp: true).reject { |l| l.empty? || l.start_with?("#") }
  rescue SystemCallError
    []
  end

  def __pw(l)
    f = l.split(":", -1)
    Passwd.new(f[0], f[1], f[2].to_i, f[3].to_i, f[4], f[5], f[6])
  end

  def __gr(l)
    f = l.split(":", -1)
    Group.new(f[0], f[1], f[2].to_i, (f[3] || "").split(","))
  end

  def getpwuid(uid = Process.uid)
    l = __lines("/etc/passwd").find { |x| x.split(":", -1)[2].to_i == uid }
    raise ArgumentError, "can't find user for #{uid}" unless l
    __pw(l)
  end

  def getpwnam(name)
    l = __lines("/etc/passwd").find { |x| x.split(":", -1)[0] == name }
    raise ArgumentError, "can't find user for #{name}" unless l
    __pw(l)
  end

  def getgrgid(gid = Process.gid)
    l = __lines("/etc/group").find { |x| x.split(":", -1)[2].to_i == gid }
    raise ArgumentError, "can't find group for #{gid}" unless l
    __gr(l)
  end

  def getgrnam(name)
    l = __lines("/etc/group").find { |x| x.split(":", -1)[0] == name }
    raise ArgumentError, "can't find group for #{name}" unless l
    __gr(l)
  end

  def passwd
    all = __lines("/etc/passwd").map { |l| __pw(l) }
    return all.first unless block_given?
    all.each { |p| yield p }
    nil
  end

  def group
    all = __lines("/etc/group").map { |l| __gr(l) }
    return all.first unless block_given?
    all.each { |g| yield g }
    nil
  end

  def getlogin
    ENV["USER"] || ENV["LOGNAME"] || (getpwuid.name rescue nil)
  end

  def setpwent; end
  def endpwent; end
  def getpwent; nil; end
  def setgrent; end
  def endgrent; end
  def getgrent; nil; end

  def sysconfdir = "/etc"

  def systmpdir = "/tmp"

  # Processors available to this process (CRuby uses sched_getaffinity).
  def nprocessors
    if (m = File.read("/proc/self/status")[/^Cpus_allowed_list:\s*(\S+)/, 1] rescue nil)
      n = m.split(",").sum { |r| a, b = r.split("-").map(&:to_i); b ? b - a + 1 : 1 }
      return n if n > 0
    end
    s = File.read("/sys/devices/system/cpu/online").strip rescue "0"
    s.split(",").sum { |r| a, b = r.split("-").map(&:to_i); b ? b - a + 1 : 1 }
  end

  def uname
    rd = ->(f) { File.read("/proc/sys/kernel/#{f}").chomp rescue "" }
    { sysname: "Linux", nodename: rd.("hostname"), release: rd.("osrelease"),
      version: rd.("version"), machine: RbConfig::CONFIG["host_cpu"] }
  end

  def sysconf(name)
    case name
    when SC_PAGESIZE then 4096
    when SC_CLK_TCK then 100
    when SC_NPROCESSORS_ONLN, SC_NPROCESSORS_CONF then nprocessors
    when SC_OPEN_MAX then 1024
    when SC_ARG_MAX then 2_097_152
    when SC_NGROUPS_MAX then 65_536
    when SC_CHILD_MAX
      n = Process.getrlimit(Process::RLIMIT_NPROC)[0]
      n == Process::RLIM_INFINITY ? nil : n
    else
      SYSCONF_FIXED.fetch(name) { raise Errno::EINVAL, "sysconf" }
    end
  end

  def confstr(name)
    raise Errno::EINVAL, "confstr" unless name == CS_PATH
    "/bin:/usr/bin"
  end
end
require "rbconfig"
