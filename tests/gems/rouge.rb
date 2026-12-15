# rouge: lex + format Ruby, JSON and shell with the HTML and terminal formatters
require "rouge"
code = { "ruby" => "class Foo < Bar\n  def x(a = 1, *b) = \"s\#{a}\" if b\nend\n# c\n",
         "json" => "{\"a\": [1, 2.5, true, null]}",
         "shell" => "for f in *.rb; do echo \"$f\" | grep -c x; done" }
code.each do |lang, src|
  lexer = Rouge::Lexer.find(lang)
  puts Rouge::Formatters::HTML.new.format(lexer.lex(src))
  puts Rouge::Formatters::Terminal256.new.format(lexer.lex(src)).inspect
end
p Rouge::Lexer.guess(filename: "x.py").tag, Rouge::Lexers::Ruby.lex("1 + 2").map { |t, v| [t.qualname, v] }
p Rouge::Lexer.all.size > 100
