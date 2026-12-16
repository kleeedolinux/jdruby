# parallel gem in process mode (what `rubocop` uses by default for several files): fork
# workers that talk over pipes with Marshal, one Ruby thread per worker in the parent.
# CRuby 4.0.9: [1, 4, 9, 16, 25, 36, 49, 64] then :done; jdruby hung (railties
# generated-app bin/rubocop 2 F, killed at 600 s).
require "parallel"
p Parallel.map(1..8, in_processes: 3) { |i| i * i }
p :done
