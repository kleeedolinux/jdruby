#!/usr/bin/env bash
# Verbose-level parse warnings ($VERBOSE true / -w) are never printed by jdruby:
# CRuby 4.0.9 prints "c1w.rb:2: warning: assigned but unused variable - x" for all three
# runs below (railties plugin_test_runner_test test_warnings_option 1 F).
B=${1:-jdruby}
D=$(mktemp -d); printf 'def m\n  x = 1\nend\nm\np 1\n' > "$D/c1w.rb"
"$B" -w "$D/c1w.rb"
"$B" -w -e "require '$D/c1w.rb'"
"$B" -e "\$VERBOSE = true; require '$D/c1w.rb'"
rm -rf "$D"
