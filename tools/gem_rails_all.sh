#!/usr/bin/env bash
# Snapshot this checkout + binary, then run every Rails component suite detached (box).
#   bash tools/gem_rails_all.sh <tag> [component...]
# Snapshot: ~/jdruby/snap-<tag> (tree + bin/jdruby). Results: ~/jdruby/rails-suite-<tag>/<c>/
# (summary.txt per component) and ~/jdruby/rails-suite-<tag>/totals.txt. Prints the PID.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TAG="${1:?usage: tools/gem_rails_all.sh <tag> [component...]}"; shift
CS=("$@"); [ ${#CS[@]} -eq 0 ] && CS=(activesupport activemodel activejob actionview actionpack actionmailer actioncable activerecord railties activestorage)
JD0="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
S="$HOME/jdruby/snap-$TAG"; R="$HOME/jdruby/rails-suite-$TAG"
rm -rf "$S"; mkdir -p "$S/bin" "$R"
cp -r "$ROOT/lib" "$ROOT/tools" "$ROOT/tests" "$S/"
cp "$JD0" "$S/bin/jdruby"
# private copy of the Rails checkout: two runs on one checkout share sqlite files and
# railties tmp/fixtures (std14f/c1as were corrupted that way)
if [ -z "${RAILS_SRC:-}" ]; then
  rm -rf "$S/rails"; cp -a "$HOME/jdruby/ext/rails" "$S/rails"; export RAILS_SRC="$S/rails"
fi
(
  for c in "${CS[@]}"; do
    g='test/**/*_test.rb'
    ro="${RUBYOPT:-}"
    case $c in
      # no libvips on the box: tests/gems/rails_suite/novips.rb
      # libvips/ffmpeg/poppler/mupdf installed on the box by compat1 (2026-12-15); the
      # stand-in is only used when libvips is really absent
      activestorage) [ -e /usr/lib/x86_64-linux-gnu/libvips.so.42 ] || ro="$ro -r$S/tests/gems/rails_suite/novips.rb" ;;
      # no redis-server on the box: in-process RESP fake, exports REDIS_URL (redis_test.rb)
      # + websocket-driver 0.8.0 as upstream's Gemfile.lock (cable_gems.rb)
      actioncable) ro="$ro -r$S/tests/gems/rails_suite/cable_gems.rb -r$S/tests/gems/rails_suite/fake_redis.rb" ;;
      # generator tests use Bundler.with_original_env & co (upstream runs under bundle exec)
      railties) ro="$ro -rbundler/setup" ;;
    esac
    case $c in
      railties) g='test/generators/*_test.rb' ;;
      # sqlite3 only, same selection as activerecord/Rakefile test:sqlite3 (adapters/ only
      # sqlite3); arel is counted separately (its files only work loaded together)
      activerecord) g='test/cases/*_test.rb test/cases/[!a]*/**/*_test.rb test/cases/a[!dr]*/**/*_test.rb test/cases/adapters/sqlite3/**/*_test.rb' ;;
    esac
    echo "$c $(RUBYOPT="$ro" ARCONN=sqlite3 JD=$S/bin/jdruby OUT=$R/$c TMO=${TMO:-300} bash $S/tools/gem_rails_suite.sh $c "$g" | tail -1)" >> "$R/totals.txt"
  done
  echo done >> "$R/totals.txt"
) > "$R/run.log" 2>&1 < /dev/null &
echo "pid $!"
