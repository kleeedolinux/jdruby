# parser + ast: parse Ruby source, walk the AST, rewrite a node, unparse via Source::TreeRewriter
require "parser/current"
src = "def add(a, b = 2)\n  a + b * 3\nend\nputs add(1)\n"
ast = Parser::CurrentRuby.parse(src)
p ast.type, ast.children.size
p ast.children[0].children[0], ast.children[0].children[2].type
class Ren < Parser::TreeRewriter
  def on_send(n)
    replace(n.loc.selector, "minus") if n.children[1] == :+
    super
  end
end
buf = Parser::Source::Buffer.new("(x)", source: src)
p Ren.new.rewrite(buf, Parser::CurrentRuby.new.parse(buf)).lines[1]
include AST::Sexp
p s(:int, 1) == Parser::CurrentRuby.parse("1")
begin
  Parser::CurrentRuby.parse("def (")
rescue Parser::SyntaxError => e
  p e.class
end
