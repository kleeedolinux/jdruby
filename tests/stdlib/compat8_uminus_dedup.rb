# String#-@ returns the interned copy shared with frozen literals (CRuby 4.0.9)
dynamic = %w(this string is frozen).join(" ").freeze
p dynamic.equal?("this string is frozen".freeze)
p (-dynamic).equal?("this string is frozen".freeze)
p (-dynamic).equal?((-"this string is frozen").freeze)
p (-"unfrozen string").equal?(-"unfrozen string")
