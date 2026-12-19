# frozen_string_literal: true
# User and group lookups and POSIX queries are shared with static bundles.
require "jdruby/etc_native.so"

module Etc
  VERSION = "1.4.6"

  Passwd = Struct.new(:name, :passwd, :uid, :gid, :gecos, :dir, :shell) do
    def self.each(&blk)
      return enum_for(__method__) unless blk
      Etc.passwd(&blk)
      self
    end
  end
  Group = Struct.new(:name, :passwd, :gid, :mem) do
    def self.each(&blk)
      return enum_for(__method__) unless blk
      Etc.group(&blk)
      self
    end
  end
  Passwd.extend(Enumerable)
  Group.extend(Enumerable)

  require "jdruby/etc_static" unless const_defined?(:SC_ARG_MAX, false)

  module_function

  def passwd
    return getpwent unless block_given?
    raise RuntimeError, "parallel passwd iteration" if @reading_users
    @reading_users = true
    begin
      setpwent
      while (entry = getpwent)
        yield entry
      end
    ensure
      endpwent
      @reading_users = false
    end
    nil
  end

  def group
    return getgrent unless block_given?
    raise RuntimeError, "parallel group iteration" if @reading_groups
    @reading_groups = true
    begin
      setgrent
      while (entry = getgrent)
        yield entry
      end
    ensure
      endgrent
      @reading_groups = false
    end
    nil
  end

  def sysconfdir = "/etc"
  def systmpdir = "/tmp".dup.force_encoding(Encoding.find("filesystem"))
end
