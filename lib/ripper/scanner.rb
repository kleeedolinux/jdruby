# frozen_string_literal: true
require "strscan"

class Ripper
  SCANNER_EVENTS = %i[
    CHAR __end__ backref backtick comma comment const cvar embdoc embdoc_beg
    embdoc_end embexpr_beg embexpr_end embvar float gvar heredoc_beg heredoc_end
    ident ignored_nl ignored_sp imaginary int ivar kw label label_end lbrace
    lbracket lparen nl op period qsymbols_beg qwords_beg rational rbrace
    rbracket regexp_beg regexp_end rparen semicolon sp symbeg symbols_beg tlambda
    tlambeg tstring_beg tstring_content tstring_end words_beg words_sep
  ].freeze
  SCANNER_EVENT_TABLE = SCANNER_EVENTS.to_h { |event| [event, 1] }.freeze

  STATES = %w[BEG END ENDARG ENDFN ARG CMDARG MID FNAME DOT CLASS LABEL LABELED FITEM].freeze
  STATES.each_with_index { |name, i| const_set("EXPR_#{name}", 1 << i) }
  EXPR_NONE = 0
  EXPR_BEG_ANY = EXPR_BEG | EXPR_MID | EXPR_CLASS
  EXPR_ARG_ANY = EXPR_ARG | EXPR_CMDARG
  EXPR_END_ANY = EXPR_END | EXPR_ENDARG | EXPR_ENDFN
  def self.lex_state_name(value)
    bits = value.to_int
    return "NONE" if bits.zero?
    names = []
    STATES.each_with_index { |name, i| names << name if bits[i] == 1 }
    names.join("|")
  end
  def self.lex(*args, **kw) = Lexer.new(*args).lex(**kw)
  def self.tokenize(*args, **kw) = Lexer.new(*args).tokenize(**kw)

  class Lexer < Ripper
    class State
      attr_reader :to_int
      alias to_i to_int
      def initialize(value)
        @to_int = value.to_int
        freeze
      end
      def to_s = Ripper.lex_state_name(to_int)
      alias inspect to_s
      def ==(other) = other.respond_to?(:to_int) && other.to_int == to_int
      def [](key) = (to_int if key == 0 || key == :to_int)
      def pretty_print(q) = q.text(to_s)
      def &(other) = State.new(to_int & other.to_int)
      def |(other) = State.new(to_int | other.to_int)
      def allbits?(mask) = to_int.allbits?(mask.to_int)
      def anybits?(mask) = to_int.anybits?(mask.to_int)
      def nobits?(mask) = to_int.nobits?(mask.to_int)
    end

    # IRB and syntax highlighters expect mutable token records from #scan.
    class Elem
      attr_accessor :pos, :event, :tok, :state, :message
      def initialize(pos, event, tok, state, message = nil)
        @pos, @event, @tok = pos, event, tok
        @state = state.is_a?(State) ? state : State.new(state)
        @message = message
      end
      def to_a
        values = [pos, event, tok, state]
        values << message if message
        values
      end
      def [](*args) = to_a[*args]
      def to_s
        suffix = message ? ": #{message}" : ""
        "#<#{self.class}: #{event}@#{pos.join(':')}:#{state}: #{tok.inspect}#{suffix}>"
      end
      alias inspect to_s
      def pretty_print(q) = q.text(to_s)
    end

    KEYWORDS = %w[
      BEGIN END __ENCODING__ __FILE__ __LINE__ alias and begin break case class
      def defined? do else elsif end ensure false for if in module next nil not
      or redo rescue retry return self super then true undef unless until when
      while yield
    ].freeze
    PUNCT = {
      "(" => :lparen, ")" => :rparen, "[" => :lbracket, "]" => :rbracket,
      "{" => :lbrace, "}" => :rbrace, "," => :comma, ";" => :semicolon,
      "." => :period, "->" => :tlambda
    }.freeze
    NUMBER = /(?:(?:0[xX][\da-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|0[dD][\d_]+)r?|\d[\d_]*(?:\.[\d_]+)?(?:[eE][+-]?[\d_]+|r)?)i?/
    OPERATOR = /(?:\.\.\.?|&\.|::|=>|->|===|<=>|(?:\*\*|<<|>>|&&|\|\||[+\-*\/%&|^])=?|!=|=~|!~|==|>=|<=|[=~<>!?:])/
    WORD = /[a-zA-Z_\u0080-\u{10ffff}][a-zA-Z_0-9\u0080-\u{10ffff}]*[!?]?/
    attr_reader :errors
    def tokenize(**kw) = lex(**kw).map { |e| e[2] }
    def parse(**kw) = lex(**kw).map { |entry| Elem.new(*entry) }
    def scan(**kw)
      values = parse(**kw)
      return values if errors.empty?
      (errors + values).sort_by { |e| [*e.pos, e.message ? 0 : 1] }
    end
    def lex(raise_errors: false)
      @errors = []
      return [] if @scan
      diagnostics = __jd_parse_errors(source, filename, @first_line)
      @error_seen = !diagnostics.empty?
      @scan = StringScanner.new(source)
      @line, @col = @first_line, 0
      @state = EXPR_BEG
      @command = true
      @in_def = false
      @end_seen = false
      @parens = []
      @out = []
      @locals = {}
      @regexp_ends = {}
      @block_starts = {}
      @block_pipes = {}
      __jd_syntax_nodes(source, filename, @first_line).each do |kind, from, to, _line, _column, _depth|
        case kind
        when :LocalVariableRead then @locals[from] = true
        when :RegularExpression, :MatchLastLine then @regexp_ends[from] = to
        when :Block then @block_starts[from] = true
        when :BlockParameters then @block_pipes[from] = @block_pipes[to - 1] = true
        end
      end
      read_token until @scan.eos?
      @errors = error_tokens(diagnostics)
      raise SyntaxError, @errors.first.message if raise_errors && @error_seen
      @out
    end

    private

    def error_tokens(diagnostics)
      if !diagnostics.empty? && !@out.empty? && !@parens.empty?
        # A missing closing delimiter at EOF is reported on the last
        # token, including trailing whitespace. Prism can also report
        # errors in enclosing definitions while recovering from it.
        at, _event, text, state = @out.last
        close = @parens.last.last
        message = "syntax error, unexpected end-of-input, expecting '#{close}'"
        return [Elem.new(at, :on_parse_error, text, state, message)]
      end
      diagnostics.map do |line, column, message|
        pos = [line, column]
        entry = @out.find { |e| e[0] == pos }
        Elem.new(pos, :on_parse_error, entry ? entry[2] : "", entry ? entry[3] : @state, message)
      end
    end

    def emit(type, text, bits = @state)
      @out << [[@line, @col], :"on_#{type}", text, State.new(bits)]
      @state = bits
      @command = false unless [:sp, :ignored_nl, :comment].include?(type)
      if text.include?("\n")
        @line += text.count("\n")
        @col = text.bytesize - text.b.rindex("\n") - 1
        if text.end_with?("\n") && type != :ignored_nl
          @command = true
          @state = EXPR_BEG
          @in_def = false
        end
      else
        @col += text.bytesize
      end
    end

    def read_token
      s = @scan
      pos = s.pos
      if (word = s.scan(/[ \t\f\r\v]+|\\\r?\n/))
        emit(:sp, word)
      elsif (word = s.scan(/\n/))
        ignored = (@state & (EXPR_BEG | EXPR_DOT | EXPR_FNAME | EXPR_CLASS)) != 0 && (!@in_def || !@parens.empty?)
        emit(ignored ? :ignored_nl : :nl, word, ignored ? @state : EXPR_BEG)
      elsif (word = s.scan(/#[^\n]*\n?/))
        emit(:comment, word)
      elsif @col.zero? && (word = s.scan(/__END__(?:\r?\n|\z)/))
        @end_seen = true
        emit(:__end__, word)
        s.terminate
      elsif (ending = @regexp_ends[pos])
        raw = source.byteslice(pos...ending)
        width = raw.start_with?("%r") ? 3 : 1
        close = raw[/.[a-z]*\z/m]
        emit(:regexp_beg, raw.byteslice(0, width))
        inner = raw.byteslice(width, raw.bytesize - width - close.bytesize)
        emit(:tstring_content, inner) if inner && !inner.empty?
        emit(:regexp_end, close)
        s.pos = ending
      elsif (word = s.scan(/@@?[a-zA-Z_]\w*|\$(?:[a-zA-Z_]\w*|\d+|.)/))
        type = word.start_with?("@@") ? :cvar : word.start_with?("@") ? :ivar : :gvar
        emit(type, word, EXPR_END)
      elsif (word = s.scan(WORD))
        if @state == EXPR_FNAME || (@state == EXPR_DOT && @in_def && @parens.empty?)
          word += s.scan(/=(?![=>~])/) || ""
          emit(KEYWORDS.include?(word) ? :kw : :ident, word, EXPR_ENDFN)
        elsif KEYWORDS.include?(word) && @state != EXPR_DOT
          read_keyword(word)
        elsif (@state & (EXPR_ARG_ANY | EXPR_LABEL)) != 0 && s.scan(/:(?!:)/)
          emit(:label, word + ":", EXPR_LABELED | EXPR_ARG)
        else
          bits = @locals[pos] ? EXPR_END | EXPR_LABEL : @command ? EXPR_CMDARG : EXPR_ARG
          emit(word.match?(/\A[A-Z]/) ? :const : :ident, word, bits)
        end
      elsif (word = s.scan(NUMBER))
        type = if word.end_with?("i")
          :imaginary
        elsif word.end_with?("r")
          :rational
        elsif word.include?(".") || word.match?(/\A\d[\d_]*[eE]/)
          :float
        else
          :int
        end
        emit(type, word, EXPR_END)
      elsif (quote = s.scan(/["']/))
        emit(:tstring_beg, quote)
        content = quote == "'" ? s.scan(/(?:\\.|[^'\\])+/m) : s.scan(/(?:\\.|[^"\\])+/m)
        emit(:tstring_content, content) if content
        emit(:tstring_end, quote, EXPR_END) if s.scan(quote)
      elsif (@state & EXPR_BEG_ANY) != 0 && s.scan(/:(?=[a-zA-Z_])/)
        emit(:symbeg, ":", EXPR_FNAME)
      else
        op = s.scan(OPERATOR) || s.getch
        case op
        when "(", "[", "{"
          closer = { "(" => ")", "[" => "]", "{" => "}" }.fetch(op)
          @parens << [@in_def && @state == EXPR_ENDFN, closer]
          emit(PUNCT[op], op, @block_starts[pos] ? EXPR_BEG : EXPR_BEG | EXPR_LABEL)
        when ")", "]", "}"
          params, = @parens.pop
          emit(PUNCT[op], op, op == ")" ? EXPR_ENDFN : EXPR_END)
          @state = EXPR_BEG if params
        when "|"
          emit(:op, op, @block_pipes[pos] ? EXPR_BEG | EXPR_LABEL : EXPR_BEG)
        when ";"
          emit(:semicolon, op, EXPR_BEG)
          @command = true
          @in_def = false
        when ","
          emit(:comma, op, EXPR_BEG | EXPR_LABEL)
        when ".", "&.", "::"
          emit(PUNCT.fetch(op, :op), op, EXPR_DOT)
        when "->"
          emit(:tlambda, op, EXPR_ENDFN)
        else
          emit(:op, op, @state == EXPR_FNAME ? EXPR_ARG : EXPR_BEG)
        end
      end
    end

    def read_keyword(word)
      bits = case word
      when "def"
        @in_def = true
        EXPR_FNAME
      when "alias", "undef" then EXPR_FNAME | EXPR_FITEM
      when "class" then EXPR_CLASS
      when "return", "break", "next" then EXPR_MID
      when "self", "true", "false", "nil", "end", "redo", "retry",
           "__FILE__", "__LINE__", "__ENCODING__"
        EXPR_END
      when "super", "yield", "defined?", "not" then EXPR_ARG
      else EXPR_BEG
      end
      emit(:kw, word, bits)
      @command = true if %w[if unless until while when then elsif else do begin ensure].include?(word)
    end
  end

  class Filter
    attr_reader :lineno, :column, :state, :filename
    def initialize(src, filename = "(ripper)", lineno = 1)
      @filename = filename
      @lexer = Lexer.new(src, filename, lineno)
    end
    def parse(init = nil)
      @lexer.lex.reduce(init) do |data, (pos, event, text, state)|
        @lineno, @column = pos
        @state = state
        if respond_to?(event, true)
          send(event, text, data)
        else
          on_default(event, text, data)
        end
      end
    end
    def on_default(_event, _token, data) = data
  end
end
