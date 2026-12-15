# IO.copy_stream with a source / destination that only answers read / write through
# method_missing + respond_to_missing? (Rack::Test::UploadedFile in activestorage's DiskService)
require "stringio"
class Deleg
  def initialize(io) = (@io = io)
  def method_missing(m, *a, &b) = @io.respond_to?(m) ? @io.send(m, *a, &b) : super
  def respond_to_missing?(m, priv = false) = @io.respond_to?(m, priv) || super
end
src = Deleg.new(StringIO.new("hello delegated world"))
out = StringIO.new
p IO.copy_stream(src, out), out.string
dst = Deleg.new(StringIO.new(+""))
p IO.copy_stream(StringIO.new("abc"), dst), dst.string
p IO.copy_stream(Deleg.new(StringIO.new("0123456789")), out2 = StringIO.new, 4), out2.string
