p [Warning.method(:warn).owner, Warning.singleton_class.ancestors.include?(Warning)]
p ["deprecated", 42, false].map { |cat| begin Warning[cat]; rescue => e; e.class; end }
class C13Ignore
  def self.ignore = nil
  def ignore = nil
  def use = yield
end
class << Warning
  alias_method :c13_original_warn, :warn

  def warn(message, **kwargs)
    $c13_warnings << message[/passed to '([^']+)'/, 1] if message.include?("may be ignored")
  end
end
$c13_warnings = []
before = Warning[:strict_unused_block]
begin
  Warning[:strict_unused_block] = true
  C13Ignore.ignore { }
  C13Ignore.new.ignore { }
  C13Ignore.new.ignore { }
  C13Ignore.new.use { 42 }
  Class.new { def ignore = 1 }.new.ignore { }
  p $c13_warnings
ensure
  Warning[:strict_unused_block] = before
  class << Warning
    alias_method :warn, :c13_original_warn
    remove_method :c13_original_warn
  end
end
