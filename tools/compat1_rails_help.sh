#!/usr/bin/env bash
# compat1: `rails new --help` inside an existing app dir (railties app_generator_test), jdruby
B=${B:-$HOME/jdruby/compat1-bin/jdruby}
export PATH=$(dirname "$B"):$PATH
export GEM_HOME=$HOME/jdruby/gems-test/home GEM_PATH=$HOME/jdruby/gems-test/home
export JDRUBY_LIB=$HOME/jdruby/compat1/lib:$HOME/jdruby/stdlib-4.0
export BUNDLE_GEMFILE=$HOME/jdruby/compat1/tests/gems/rails_suite/Gemfile RAILS_SRC=$HOME/jdruby/ext/rails
D=$(mktemp -d /tmp/compat1_rh.XXXX); cd "$D" || exit 1
mkdir -p app/config app/bin; printf 'require_relative "application"\n' > app/config/environment.rb
printf '#!/usr/bin/env ruby\n' > app/bin/rails; touch app/config/application.rb
cd app
"$B" -rbundler/setup $RAILS_SRC/railties/exe/rails new --help > out.txt 2> err.txt; echo "rc=$?"
head -5 out.txt; echo "--- err"; head -12 err.txt
cd /; rm -rf "$D"
