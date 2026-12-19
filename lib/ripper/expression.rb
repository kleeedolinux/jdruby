# frozen_string_literal: true
# Translate the source locations and child order of the embedded Prism tree.
# A missing representation must not look like a successfully parsed program.
class Ripper
  PARSER_EVENT_TABLE = {
    program: 1, stmts_new: 0, stmts_add: 2, void_stmt: 0,
    class: 3, module: 2, def: 3, defs: 5, params: 7, paren: 1, bodystmt: 4,
    rest_param: 1, kwrest_param: 1, blockarg: 1, var_ref: 1, var_field: 1,
    assign: 2, opassign: 3, vcall: 1, fcall: 1, call: 3, command: 2,
    command_call: 4, method_add_arg: 2, arg_paren: 1, args_new: 0, args_add: 2,
    args_add_block: 2, binary: 3, unary: 2, string_literal: 1, string_content: 0,
    string_add: 2, symbol_literal: 1, symbol: 1, array: 1, hash: 1,
    regexp_literal: 2, regexp_new: 0, regexp_add: 2,
    assoclist_from_args: 1, assoc_new: 2, bare_assoc_hash: 1, const_ref: 1, const_path_ref: 2,
    brace_block: 2, do_block: 2, block_var: 2, method_add_block: 2, aref: 2,
    return: 1, return0: 0, if: 3, unless: 3, else: 1, if_mod: 2, unless_mod: 2,
    parse_error: 1
  }.freeze
  PARSER_EVENTS = PARSER_EVENT_TABLE.keys.freeze
  EVENTS = (PARSER_EVENTS + SCANNER_EVENTS).freeze

  def self.sexp(*args, raise_errors: false)
    SexpBuilderPP.new(*args).parse(raise_errors: raise_errors)
  end
  def self.sexp_raw(*args, raise_errors: false)
    SexpBuilder.new(*args).parse(raise_errors: raise_errors)
  end

  # Default Ripper handlers return the first argument. A subclass may
  # override any handler, returning its own values for subsequent events.
  (EVENTS - [:parse_error]).each do |event|
    define_method(:"on_#{event}") { |*values| values.first }
    private :"on_#{event}"
  end

  private
  def event_listener? = self.class != Ripper

  def dispatch_events
    lexer = Lexer.new(source, @filename, @first_line)
    stream = lexer.lex
    @end_seen = lexer.end_seen?
    @scanner_values = {}
    @unread = stream.reverse
    tree = SexpBuilder.new(source, @filename, @first_line).send(:translate, true)
    result = dispatch_expression(tree)
    advance_scanner
    result
  ensure
    @unread = @scanner_values = nil
  end

  def advance_scanner(position = nil)
    until @unread.empty?
      break if position && (@unread.last[0] <=> position).positive?
      at, event, @current_token, bits = @unread.pop
      @lineno, @column = at
      @current_state = bits.to_int
      @scanner_values[at] = send(event, @current_token)
    end
  end

  def dispatch_expression(node)
    return node unless node.is_a?(Array)
    tag = node.first
    return node.map { |item| dispatch_expression(item) } unless tag.is_a?(Symbol)
    if tag.to_s.start_with?("@")
      advance_scanner(node[2])
      return @scanner_values.fetch(node[2], node[1])
    end
    values = node.drop(1).map { |item| dispatch_expression(item) }
    advance_scanner if tag == :program
    send(:"on_#{tag}", *values)
  end

  class SexpBuilder < Ripper
    attr_reader :error
    def on_parse_error(message)
      @error = message
    end
    def parse(raise_errors: false)
      super()
      if error?
        if raise_errors
          # The lexer can locate EOF errors on their last token and infer
          # the expected closing delimiter, even after parser recovery.
          Lexer.new(source, filename, @first_line).lex(raise_errors: true)
          raise SyntaxError, error
        end
        return nil
      end
      translate(false)
    end

    private
    def event_listener? = false
    def translate(recover)
      @recover = recover
      rows = __jd_syntax_nodes(source, @filename, @first_line)
      ancestors = []
      rows.each do |kind, from, to, line, column, depth|
        node = [kind, from, to, [line, column], []]
        ancestors[depth - 1][4] << node if depth.positive?
        ancestors[depth] = node
      end
      catch(:untranslated_node) { expression(ancestors.first) }
    end

    def plain? = false
    def text(node) = source.byteslice(node[1]...node[2])
    def at(node, relative)
      line, column = node[3]
      prefix = source.byteslice(node[1], relative).b
      newline = prefix.rindex("\n")
      [line + prefix.count("\n"), newline ? relative - newline - 1 : column + relative]
    end
    def token(node, type, value = text(node), offset = 0)
      [:"@#{type}", value, offset.zero? ? node[3] : at(node, offset)]
    end
    def identifier(node, value, offset)
      tag = case value
      when /\A@@/ then :cvar
      when /\A@/ then :ivar
      when /\A\$/ then :gvar
      when /\A[A-Z]/ then :const
      when /\A[a-z_]/ then :ident
      else :op
      end
      token(node, tag, value, offset)
    end
    def statements(children, leading_empty = false)
      values = children.map do |child|
        @recover ? catch(:untranslated_node) { expression(child) } : expression(child)
      end
      values.unshift([:void_stmt]) if values.empty? || leading_empty
      return values if plain?
      values.reduce([:stmts_new]) { |out, value| [:stmts_add, out, value] }
    end
    def body(node, leading_empty = false, endless = false)
      value = if node.nil?
        statements([])
      elsif endless
        expression(node.first == :Statements ? node[4].first : node)
      elsif node.first == :Statements
        statements(node[4], leading_empty)
      else
        statements([node])
      end
      [:bodystmt, value, nil, nil, nil]
    end
    def params(node)
      required, options, posts, keywords = [], [], [], []
      rest = kwrest = block = nil
      (node ? node[4] : []).each do |child|
        name = text(child)
        case child[0]
        when :RequiredParameter
          (rest || !options.empty? ? posts : required) << token(child, :ident)
        when :OptionalParameter
          options << [token(child, :ident, name[/\A\w+/]), expression(child[4].first)]
        when :RestParameter, :KeywordRestParameter, :BlockParameter
          prefix = name.start_with?("**") ? 2 : 1
          arg = name.bytesize > prefix ? token(child, :ident, name.byteslice(prefix..), prefix) : nil
          case child[0]
          when :RestParameter then rest = [:rest_param, arg]
          when :KeywordRestParameter then kwrest = [:kwrest_param, arg]
          else block = [:blockarg, arg]
          end
        when :RequiredKeywordParameter, :OptionalKeywordParameter
          label = token(child, :label, name[/\A\w+:/])
          keywords << [label, child[4].empty? ? false : expression(child[4].first)]
        else
          throw :untranslated_node
        end
      end
      [:params, required.empty? ? nil : required, options.empty? ? nil : options,
       rest, posts.empty? ? nil : posts, keywords.empty? ? nil : keywords, kwrest, block]
    end
    def definition(node)
      children = node[4].dup
      raw = text(node)
      offset = raw[/\Adef\s+/].to_s.bytesize
      receiver = nil
      if children.first && children.first[1] - node[1] == offset && ![:Parameters, :Statements].include?(children.first[0])
        target = children.shift
        receiver = expression(target)
        offset = target[2] - node[1]
        sep = raw.byteslice(offset..)[/\A(?:\.|::)/]
        throw :untranslated_node unless sep
        op = token(node, sep == "." ? :period : :op, sep, offset)
        offset += sep.bytesize
      end
      name = raw.byteslice(offset..)[/\A(?:[[:alpha:]_][[:alnum:]_]*[!?=]?|\[\]=?|[^\w(\s;]+)/]
      throw :untranslated_node unless name
      ident = identifier(node, name, offset)
      param_node = children.shift if children.first && children.first[0] == :Parameters
      arguments = params(param_node)
      parenthesized = raw.byteslice(offset + name.bytesize, 1) == "("
      arguments = [:paren, arguments] if parenthesized
      # A semicolon after ')' is part of the body. Without parentheses
      # the semicolon separates the signature from the body instead.
      header_end = param_node ? param_node[2] - node[1] : offset + name.bytesize
      suffix = raw.byteslice(header_end..)
      suffix = suffix.sub(/\A\(?\s*\)/, "") if parenthesized
      result = body(children.first, parenthesized && suffix.match?(/\A[ \t]*;/), suffix.match?(/\A[ \t]*=/))
      receiver ? [:defs, receiver, op, ident, arguments, result] : [:def, ident, arguments, result]
    end
    def args(children, with_block: true)
      values = children.map { |child| expression(child) }
      list = if plain?
        values
      else
        values.reduce([:args_new]) { |out, value| [:args_add, out, value] }
      end
      with_block ? [:args_add_block, list, false] : list
    end
    def call_expression(node)
      raw = text(node)
      children = node[4].dup
      if children.last && children.last[0] == :Block
        block = children.pop
        call = call_expression([*node.first(4), children])
        if call.first == :vcall
          call = [:method_add_arg, [:fcall, call[1]], plain? ? [] : [:args_new]]
        end
        return [:method_add_block, call, expression(block)]
      end
      arguments = children.pop if children.last && children.last[0] == :Arguments
      receiver = children.first
      if receiver
        throw :untranslated_node if children.length != 1
        offset = receiver[2] - node[1]
        if receiver[1] > node[1]
          op = raw.byteslice(0, receiver[1] - node[1]).strip
          return [:unary, (op == "+" || op == "-" ? op + "@" : op).to_sym, expression(receiver)]
        end
        tail = raw.byteslice(offset..)
        space = tail[/\A\s*/].bytesize
        tail = tail.lstrip
        offset += space
        separator = tail[/\A(?:\.|::|&\.)/]
        if tail.start_with?("[")
          return [:aref, expression(receiver), arguments && args(arguments[4])]
        end
        if !separator && arguments && arguments[4].size == 1
          op = source.byteslice(node[1] + offset...arguments[4].first[1]).strip
          return [:binary, expression(receiver), op.to_sym, expression(arguments[4].first)]
        end
        throw :untranslated_node unless separator
        sep = separator == "::" ? :"::" : token(node, separator == "." ? :period : :op, separator, offset)
        offset += separator.bytesize
      else
        offset = 0
      end
      name = raw.byteslice(offset..)[/\A[[:alpha:]_][[:alnum:]_]*[!?]?/]
      throw :untranslated_node unless name
      ident = identifier(node, name, offset)
      parentheses = raw.byteslice(offset + name.bytesize, 1) == "("
      if arguments && !parentheses
        values = args(arguments[4])
        return receiver ? [:command_call, expression(receiver), sep, ident, values] : [:command, ident, values]
      end
      value = receiver ? [:call, expression(receiver), sep, ident] : [parentheses ? :fcall : :vcall, ident]
      parentheses ? [:method_add_arg, value, [:arg_paren, arguments && args(arguments[4])]] : value
    end
    def expression(node)
      return nil unless node
      kind, _start, _finish, _location, children = node
      case kind
      when :Program
        [:program, children.empty? ? statements([]) : expression(children.first)]
      when :Statements then statements(children)
      when :Def then definition(node)
      when :Integer, :Float, :Imaginary, :Rational
        tag = { Integer: :int, Float: :float, Imaginary: :imaginary, Rational: :rational }[kind]
        value = text(node)
        if value.start_with?("-")
          [:unary, :-@, token(node, tag, value.byteslice(1..), 1)]
        else
          token(node, tag)
        end
      when :Self, :True, :False, :Nil, :SourceFile, :SourceLine, :SourceEncoding
        [:var_ref, token(node, :kw)]
      when :String
        raw = text(node)
        width = raw.start_with?("'", '"') ? 1 : 0
        content = raw.byteslice(width, raw.bytesize - width * 2)
        parts = [:string_content]
        unless content.empty?
          part = token(node, :tstring_content, content, width)
          parts = plain? ? parts + [part] : [:string_add, parts, part]
        end
        [:string_literal, parts]
      when :RegularExpression, :MatchLastLine
        raw = text(node)
        opening = raw.start_with?("%r") ? 3 : 1
        closing = raw[/.[a-z]*\z/m]
        size = raw.bytesize - opening - closing.bytesize
        items = plain? ? [] : [:regexp_new]
        if size.positive?
          value = token(node, :tstring_content, raw.byteslice(opening, size), opening)
          items = plain? ? [value] : [:regexp_add, items, value]
        end
        [:regexp_literal, items, token(node, :regexp_end, closing, opening + size)]
      when :Symbol
        value = text(node)
        return token(node, :label) if value.end_with?(":")
        [:symbol_literal, [:symbol, identifier(node, value.delete_prefix(":"), 1)]]
      when :LocalVariableRead, :ConstantRead, :GlobalVariableRead, :InstanceVariableRead, :ClassVariableRead
        [:var_ref, identifier(node, text(node), 0)]
      when :LocalVariableWrite, :ConstantWrite, :GlobalVariableWrite, :InstanceVariableWrite, :ClassVariableWrite
        name = text(node)[/\A[^\s=]+/]
        [:assign, [:var_field, identifier(node, name, 0)], expression(children.last)]
      when :Call then call_expression(node)
      when :Array then [:array, children.empty? ? nil : args(children, with_block: false)]
      when :Hash
        [:hash, children.empty? ? nil : [:assoclist_from_args, children.map { |child| expression(child) }]]
      when :KeywordHash
        [:bare_assoc_hash, children.map { |child| expression(child) }]
      when :Assoc then [:assoc_new, expression(children[0]), expression(children[1])]
      when :Block
        params, stmts = children
        stmts, params = params, nil if params && params[0] == :Statements
        args = params && expression(params)
        if text(node).start_with?("{")
          [:brace_block, args, stmts ? expression(stmts) : statements([])]
        else
          [:do_block, args, body(stmts)]
        end
      when :BlockParameters then [:block_var, params(children.first), false]
      when :Missing, :ErrorRecovery
        throw :untranslated_node unless @recover
        nil
      when :Parentheses then [:paren, expression(children.first)]
      when :And, :Or
        op = source.byteslice(children.first[2]...children.last[1]).strip.to_sym
        [:binary, expression(children.first), op, expression(children.last)]
      when :Return
        children.empty? ? [:return0] : [:return, args(children.first[4])]
      when :If, :Unless
        tag = kind == :If ? :if : :unless
        if children[1] && children[1][1] < children[0][1]
          [:"#{tag}_mod", expression(children.first), expression(children[1][4].first)]
        else
          [tag, expression(children[0]), expression(children[1]), expression(children[2])]
        end
      when :Else
        [:else, statements(children.first ? children.first[4] : [], text(node).match?(/\Aelse[ \t]*;/))]
      when :Class, :Module
        name, *rest = children
        throw :untranslated_node unless name && name[0] == :ConstantRead
        constant = [:const_ref, token(name, :const)]
        stmts = rest.pop if rest.last && rest.last[0] == :Statements
        header = rest.first || name
        leading = source.byteslice(header[2]...node[2]).match?(/\A[ \t]*;/)
        kind == :Class ? [:class, constant, expression(rest.first), body(stmts, leading)] : [:module, constant, body(stmts, leading)]
      else
        throw :untranslated_node
      end
    end
  end

  class SexpBuilderPP < SexpBuilder
    private
    def plain? = true
  end
end
