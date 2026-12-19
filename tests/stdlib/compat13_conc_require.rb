# require can consult Ractor.main? before any other use of the class.
Warning[:experimental] = false
Module.new do
  def require(feature)
    return Ractor._require(feature) unless Ractor.main?
    super
  end
  Object.prepend self
end

p Ractor.new {
  require "tempfile"
  tempfile = Tempfile.new
  begin
    [tempfile.fileno > 0, require("tempfile")]
  ensure
    tempfile.close!
  end
}.value
p [Ractor.main?, require("tempfile")]
