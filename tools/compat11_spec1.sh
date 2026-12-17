#!/usr/bin/env bash
# compat10: run ruby/spec files with $B (default compat9 bin4) using the slot lib (cwd = slot),
# print the failure headlines and the summary line, plus CRuby's summary (REF=1).
#   bash tools/compat10_spec1.sh library/socket/addrinfo/initialize_spec.rb ...
B=${B:-$HOME/compat9w/bin4/jdruby}
export JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0
cd ~/jdruby/ext/spec || exit 1
for f in "$@"; do
  for g in $(if [ -d "$f" ]; then find "$f" -name '*_spec.rb' | sort; else echo "$f"; fi); do
    echo "== $g"
    timeout ${TMO:-60} $B -O0 ~/jdruby/ext/mspec/bin/mspec-run "$g" 2>&1 | grep -aE "^[0-9]+\)$|ERROR$|FAILED$|^[A-Z][A-Za-z:]*(Error|Exception)|^Expected|examples?," -A1 | grep -av "^--$" | head -${LINES_MAX:-40}
    [ -n "${REF:-}" ] && timeout 60 ~/jdruby/ref/bin/ruby ~/jdruby/ext/mspec/bin/mspec-run "$g" 2>&1 | grep -a "examples\?,"
  done
done
