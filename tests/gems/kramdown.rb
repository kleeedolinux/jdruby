# kramdown: Markdown -> HTML / LaTeX / kramdown round trip (deterministic output)
require "kramdown"
src = <<~MD
  # Title {#top}

  Some *emphasis*, **strong**, `code` and a [link](http://example.com "t").

  * one
  * two
    1. nested
  > quote with <b>html</b>

  | a | b |
  |---|---|
  | 1 | 2 |

  ~~~ ruby
  puts 1
  ~~~

  Term
  : definition[^1]

  [^1]: The footnote.
MD
d = Kramdown::Document.new(src)
puts d.to_html
puts d.to_latex
puts d.to_kramdown
p d.warnings
