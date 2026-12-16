#!/usr/bin/env bash
# compat1: generate a Rails plugin with jdruby and time its bin/rubocop (railties
# plugin_generator_test test_generated_files_have_no_rubocop_warnings)
B=${B:-$HOME/jdruby/compat1-bin2/jdruby}
export PATH=$(dirname "$B"):$PATH
export GEM_HOME=$HOME/jdruby/gems-test/home GEM_PATH=$HOME/jdruby/gems-test/home
export JDRUBY_LIB=$HOME/jdruby/compat1/lib:$HOME/jdruby/stdlib-4.0
export BUNDLE_GEMFILE=$HOME/jdruby/compat1/tests/gems/rails_suite/Gemfile RAILS_SRC=$HOME/jdruby/ext/rails
D=$(mktemp -d /tmp/compat1_pr.XXXX); cd "$D" || exit 1
timeout 300 "$B" -rbundler/setup $RAILS_SRC/railties/exe/rails plugin new bukkits --skip-bundle --skip-git > gen.log 2>&1; echo "gen rc=$?"
cd bukkits || exit 1
head -12 bin/rubocop
if [ -n "$PERFILE" ]; then for f in $(git ls-files 2>/dev/null || find . -name "*.rb" -o -name "Gemfile" -o -name "Rakefile" -o -path "./bin/*" | sed "s|^./||"); do s=$(date +%s); timeout 30 ./bin/rubocop "$f" > one.log 2>&1; r=$?; echo "$r $(( $(date +%s) - s ))s $f"; done; else /usr/bin/time -f "%e s %M KB" timeout ${TMO:-300} ./bin/rubocop $RCARGS > rc.log 2>&1; echo "rubocop rc=$?"; tail -${N:-15} rc.log; fi
cd /; rm -rf "$D"
