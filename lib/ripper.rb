# frozen_string_literal: true
# With no native prism gem, use the embedded parser for diagnostics and
# source locations. The Ruby adapter handles tokenization and common nodes.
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
  Version = "0.1.0"
  def self.unsupported = raise(NotImplementedError, "this Ripper feature needs the prism gem")
  def self.parse(*args) = new(*args).parse
  def self.slice(*) = unsupported
  def self.dedent_string(string, width)
    columns = removed = 0
    while columns < width
      case string.getbyte(removed)
      when 32 then columns += 1
      when 9
        stop = columns + 8 - (columns % 8)
        break if stop > width
        columns = stop
      else break
      end
      removed += 1
    end
    string.slice!(0, removed) if removed.positive?
    removed
  end

  attr_reader :filename, :lineno, :column
  def initialize(src, filename = "(ripper)", lineno = 1)
    @src, @filename = src, filename
    @first_line = lineno
    @error_seen = @parsed = false
  end
  def source
    if @src.respond_to?(:gets)
      text = +""
      while (line = @src.gets)
        text << line
      end
      @src = text
    end
    @src
  end
  private :source
  def parse
    return nil if @parsed
    @parsed = true
    if event_listener?
      result = dispatch_events
    elsif source.include?("__END__")
      lexer = Lexer.new(source, @filename, @first_line)
      lexer.lex
      @end_seen = lexer.end_seen?
    end
    __jd_parse_errors(source, @filename, @first_line).each do |line, column, message|
      @lineno, @column, @error_seen = line, column, true
      # Prism supplies a diagnostic heading before this Ripper parser event.
      on_parse_error(message.delete_prefix("invalid method name; a "))
    end
    error? ? nil : result
  ensure
    @lineno = @column = @current_token = @current_state = nil
  end
  def on_parse_error(message) = message
  private :on_parse_error
  def error? = @error_seen
  def end_seen? = !!@end_seen
  def encoding = @src.respond_to?(:encoding) ? @src.encoding : Encoding::UTF_8
  def yydebug = false
  def yydebug=(_v)
  end
  def state = @current_state
  def token = @current_token
end
require_relative "ripper/scanner"
require_relative "ripper/expression"
end
