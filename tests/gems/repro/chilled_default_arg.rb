# -*- coding: us-ascii -*-
# frozen_string_literal: true
# railties generator tests (~10 F, output polluted in child processes): erb.rb starts with
# a coding line, then `# frozen_string_literal: true` on line 2; jdruby does not honour the
# magic comment there, so literals are chilled and warn under Warning[:deprecated].
# CRuby 4.0: true / FrozenError
p "lit".frozen?
Warning[:deprecated] = true
s = "abc"
p((s << "d" rescue $!.class))
