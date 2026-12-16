# frozen_string_literal: true
# ripper for jdruby: CRuby's Ripper is a C extension built from parse.y, which jdruby does
# not have. This stub lets `require "ripper"` succeed (so libraries that merely load it
# work) and makes every parse entry point raise NotImplementedError, so code that really
# needs Ripper fails loudly. Libraries with a choice should use Prism (the prism gem
# builds and works under jdruby).
#
# When the prism gem (with its C extension) is loadable, `Ripper` is Prism's
# Ripper-compatibility layer instead (Prism::Translation::Ripper: lex, sexp, sexp_raw,
# SexpBuilder, event dispatch), exactly what prism's own ripper/shim.rb does.
jd_prism_ripper = begin
  require "prism"
  # take the translation layer from the same copy as the loaded prism.rb: a bare require
  # can resolve to a newer prism gem on $LOAD_PATH whose ripper.rb calls a different
  # Prism::Source.for arity (rspec-support Source#ast crashed with ArgumentError).
  jd_prism_rb = $LOADED_FEATURES.reverse_each.find { |f| f.end_with?("/prism.rb") }
  jd_prism_tr = jd_prism_rb && File.join(File.dirname(jd_prism_rb), "prism/translation/ripper.rb")
  if jd_prism_tr && File.exist?(jd_prism_tr)
    require jd_prism_tr
  else
    require "prism/translation/ripper"
  end
  true
rescue LoadError
  false
end
if jd_prism_ripper
  # CRuby's Ripper (bison) has already dispatched the parser events of everything reduced
  # before a syntax error when it reports it; Prism's translation only reports the error.
  # Visit Prism's error-recovered tree too, so event-based parsers see the code before the
  # error (actionview RipperTracker on `<%= render layout: "x" do %>`); #parse stays nil.
  module JDRubyRipperErrorEvents
    def parse
      r = super
      if r.nil? && error? && !@__jd_recovering
        @__jd_recovering = true
        orig = @result
        begin
          # blocks left open (ERB templates) are the common case: close them and visit that
          # tree; otherwise Prism's error-recovered tree
          src = source.dup
          fixed = nil
          5.times do
            src << "\nend"
            res = Prism.parse(src, partial_script: true, version: "current")
            break fixed = res if res.success?
          end
          @result = fixed if fixed
          @result.value.accept(self)
        rescue StandardError, NotImplementedError
          nil
        ensure
          @result = orig
        end
      end
      r
    end
  end
  Prism::Translation::Ripper.prepend(JDRubyRipperErrorEvents)
  Ripper = Prism::Translation::Ripper unless defined?(::Ripper)
else
class Ripper
  Version = "0.1.0 (jdruby stub)"
  PARSER_EVENT_TABLE = {}.freeze
  SCANNER_EVENT_TABLE = {}.freeze
  PARSER_EVENTS = [].freeze
  SCANNER_EVENTS = [].freeze
  EVENTS = [].freeze
  class Filter
    def initialize(*) = raise(NotImplementedError, "Ripper is not available in jdruby")
  end
  class Lexer < Ripper; end
  class SexpBuilder < Ripper; end
  class SexpBuilderPP < SexpBuilder; end

  def self.unsupported = raise(NotImplementedError, "Ripper is not available in jdruby (use Prism)")
  def self.parse(*) = unsupported
  def self.lex(*, **) = unsupported
  def self.tokenize(*, **) = unsupported
  # nil is Ripper's documented "could not parse" result: callers such as rspec-support
  # (source.rb:57 raises SyntaxError on nil, which rspec-core's snippet extractor rescues)
  # degrade gracefully instead of crashing.
  def self.sexp(*, **) = nil
  def self.sexp_raw(*, **) = nil
  def self.slice(*) = unsupported
  def self.dedent_string(*) = unsupported

  attr_reader :filename, :lineno, :column
  def initialize(src, filename = "(ripper)", lineno = 1)
    @src, @filename, @lineno, @column = src, filename, lineno, 0
  end
  def parse = Ripper.unsupported
  def error? = false
  def end_seen? = false
  def encoding = @src.respond_to?(:encoding) ? @src.encoding : Encoding::UTF_8
  def yydebug = false
  def yydebug=(_v)
  end
  def state = nil
  def token = nil
end
end
