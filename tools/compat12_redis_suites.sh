#!/usr/bin/env bash
# compat12: sidekiq v8.1.8's own minitest suite (one process per test file) against a real
# redis-server built from source without sudo (~/compat11w/redis-src), CRuby (~/cmp1) and
# JDRuby side by side; the server listens on port 27501 and is stopped at the end.
# Bundler is replaced by tools/compat12_sidekiq_shim.rb (installed gems on both sides).
#   JD=<jdruby> ROOT_LIB=<lib> bash tools/compat12_redis_suites.sh [test files...]
# Prints one line per file and side: "<file> <side> rc=<rc> <minitest summary>".
JD=${JD:-$CARGO_TARGET_DIR/release/jdruby}
ROOT_LIB=${ROOT_LIB:-$(cd "$(dirname "$0")/.." && pwd)/lib}
SHIM=$(cd "$(dirname "$0")" && pwd)/compat12_sidekiq_shim.rb
RS=~/compat11w/redis-src/redis-stable/src/redis-server
P=27501
SRC=~/compat12w/src/sidekiq
[ -d "$SRC" ] || git clone -q --depth 1 --branch v8.1.8 https://github.com/sidekiq/sidekiq "$SRC" || exit 1
D=$(mktemp -d /tmp/compat12_redis.XXXX)
$RS --port $P --save '' --appendonly no --dir "$D" --daemonize no > "$D/server.log" 2>&1 &
SP=$!
for i in $(seq 1 50); do (echo > /dev/tcp/127.0.0.1/$P) 2>/dev/null && break; sleep 0.1; done
export REDIS_URL=redis://127.0.0.1:$P/0
cd "$SRC" || exit 1
FILES="$*"; [ -n "$FILES" ] || FILES=$(ls test/*_test.rb | grep -v -E "rails_test|job_generator_test|profiling_test|deploy_test")
for f in $FILES; do
  for who in cruby jdruby; do
    if [ $who = cruby ]; then
      out=$(GEM_HOME=~/cmp1/gems GEM_PATH=$HOME/cmp1/gems:$HOME/cmp1/ruby/lib/ruby/gems/4.0.0 timeout ${TMO:-300} ~/cmp1/ruby/bin/ruby -Ilib -Itest -r"$SHIM" "$f" 2>&1)
    else
      out=$(GEM_HOME=$HOME/compat9w/gems GEM_PATH=$HOME/compat9w/gems JDRUBY_LIB=$ROOT_LIB:$HOME/jdruby/stdlib-4.0 timeout ${TMO:-300} $JD -Ilib -Itest -r"$SHIM" "$f" 2>&1)
    fi
    rc=$?
    echo "$f $who rc=$rc $(echo "$out" | grep -a -E "runs, .* assertions" | tail -1)"
    [ $rc -ne 0 ] && [ -n "${SHOW:-}" ] && echo "$out" | grep -a -E "Error|Failure|rror:" | head -${SHOW}
  done
done
${RS%-server}-cli -p $P shutdown nosave > /dev/null 2>&1 || kill $SP 2>/dev/null
sleep 0.5; kill -9 $SP 2>/dev/null; wait $SP 2>/dev/null
rm -rf "$D"
