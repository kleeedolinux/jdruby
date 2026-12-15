# Finds the cache_coder_test entry whose Marshal.load fails (std7). Needs activesupport.
require "active_support"
require "active_support/cache"
require "active_support/core_ext/integer/time"
module Ser
  extend self
  def dump(e) = "SERIALIZED:" + Marshal.dump(e)
  def load(d) = Marshal.load(d.delete_prefix!("SERIALIZED:"))
end
coder = ActiveSupport::Cache::Coder.new(Ser, nil)
s = "x" * 100
vals = [nil, true, 1, "", "ümlaut", [*0..255].pack("C*"), { string: s }, s, s.b, s.encode("US-ASCII"), s.encode("Windows-1252")]
vers = [nil, "", "ümlaut", [*0..255].pack("C*"), "x" * 256]
vals.each_with_index do |v, i|
  vers.each_with_index do |ver, j|
    e = ActiveSupport::Cache::Entry.new(v, version: ver)
    d = coder.dump(e)
    begin
      coder.load(d).value
    rescue => ex
      puts "FAIL val=#{i} ver=#{j} #{ex.message} len=#{d.bytesize}"
      puts d.byteslice(0, 40).inspect
    end
  end
end
puts "done"
