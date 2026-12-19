require "ripper"

class C13Parse < Ripper
  attr_reader :errors
  def on_parse_error(message)
    (@errors ||= []) << message
  end
end
$c13_parsed = false
["def ==(other) = true", "def writer=(x) = x", "def []=(k,v) = v"].each do |definition|
  parser = C13Parse.new("$c13_parsed = true\nclass C13Source\n#{definition}\nend\n")
  parser.parse
  p [parser.error?, parser.errors, $c13_parsed]
end

code = "def double(n); n * 2; end"
p Ripper.lex(code).map { |at, kind, token, state| [at, kind, token, state.to_s] }
p Ripper.tokenize(code).join
p Ripper.sexp(code)
p Ripper.sexp_raw("def answer; 41; end", "answer.rb", 7)
p Ripper.sexp("x = [1, nil, true]")
p Ripper.sexp("def missing(")
["foo(7, b: 2)", "obj&.call(3)", "class A; def self.hello() = 22; end", "a = /v/i; p a"].each do |source|
  p Ripper.sexp(source)
end

tokens = Ripper::Lexer.new("value ** 2\n").scan
p tokens.map { |elem| [elem.pos, elem.event, elem.tok, elem.state.to_s] }
line = +" \t  item"
p [Ripper.dedent_string(line, 8), line]
["foo(\n", "def my_method(", "input\n__END__\nignored"].each do |input|
  lexer = Ripper::Lexer.new(input)
  p lexer.scan.map { |e| [e.pos, e.event, e.tok, e.state.to_s, e.message] }
  p [lexer.end_seen?, lexer.lineno, lexer.column]
  parser = Ripper.new(input)
  p [parser.parse, parser.error?, parser.end_seen?, parser.lineno, parser.column]
end

class C13Commands < Ripper
  attr_reader :commands
  def initialize(*args)
    super
    @commands = []
  end
  def on_command(name, args)
    @commands << name
    super
  end
end
["render partial: 'body'", "render layout: 'body' do", "foo 1, 2\nbar("].each do |input|
  parser = C13Commands.new(input)
  p [parser.parse, parser.error?, parser.commands]
end

lexer = Ripper::Lexer.new("foo(")
before = lexer.errors
token = lexer.scan.first
p [token.to_s, token.inspect, token.to_a, token.state[0], token.state[:to_int], token.state[1]]
p [before, lexer.errors.map(&:to_s), lexer.scan, lexer.errors]
[:lex, :sexp].each do |operation|
  begin
    Ripper.public_send(operation, "def f(", raise_errors: true)
  rescue SyntaxError => e
    p [e.class, e.message]
  end
end
