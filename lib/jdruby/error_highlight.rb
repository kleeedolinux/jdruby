# frozen_string_literal: true
# JDRuby: CRuby boots with error_highlight loaded, so code calls ErrorHighlight.spot without
# requiring it (activesupport core_ext/thread/backtrace/location.rb, used by ActionDispatch's
# exception pages: 46 actionpack errors). The real library needs RubyVM::AbstractSyntaxTree
# or Prism node locations, which jdruby does not provide; this stand-in (autoloaded from
# misc.rs) has the same API and finds no spot, so callers print plain backtraces.
module ErrorHighlight
  VERSION = "0.7.1"

  def self.spot(_obj, **_opts) = nil

  class DefaultFormatter
    def self.message_for(_spot) = ""
    def self.max_snippet_width = 100
    def self.max_snippet_width=(_v); end
  end

  def self.formatter = (@formatter ||= DefaultFormatter)

  def self.formatter=(f)
    @formatter = f
  end
end
