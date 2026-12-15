# encoding: utf-8
# \b / \w with non-ASCII letters in UTF-8 strings (ActiveSupport titleize/uncountable).
# CRuby: 0 / "Über Ñoño" / "¿Por Qué?" / true
p("ü" =~ /\w/)
p "über ñoño".gsub(/\b(?<!\w['’`()])[[:alpha:]]/) { |m| m.upcase }
p "¿por qué?".gsub(/\b(?<!\w['’`()])[[:alpha:]]/) { |m| m.upcase }
p(/\b猫\z/i.match?("猫"))
