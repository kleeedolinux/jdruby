#!/usr/bin/env bash
# Copies the pure-Ruby standard library of the reference CRuby install into a
# jdruby library directory (default: ~/jdruby/stdlib-4.0, which a development
# build of jdruby finds as <repo>/../stdlib-4.0; an installed jdruby uses
# <prefix>/lib/jdruby/4.0).
#   tools/stdlib_sync.sh [dest] [ref-prefix]
# Copied: lib/ruby/4.0.0/**/*.rb (minus the arch dir and rbconfig.rb, which jdruby
# provides itself in lib/), and the lib/ dirs of the bundled gems. C extensions
# (.so) are never copied: jdruby provides those features natively (jdruby-core,
# vm().builtin_features) or as Ruby under lib/.
set -euo pipefail
DEST="${1:-$HOME/jdruby/stdlib-4.0}"
REF="${2:-$HOME/jdruby/ref/ruby-4.0}"
SRC="$REF/lib/ruby/4.0.0"
mkdir -p "$DEST"
rsync -a --delete --prune-empty-dirs \
  --exclude='x86_64-linux/' --exclude='/rbconfig.rb' \
  --include='*/' --include='*.rb' --include='*.erb' --include='*.yml' --exclude='*' \
  "$SRC/" "$DEST/"
# Ruby-source parts of CRuby's core that jdruby loads lazily (see lib/jdruby/*.rb).
SRCDIR="${JDRUBY_RUBY_SRC:-$HOME/jdruby/ref/src/ruby-4.0.9}"
mkdir -p "$DEST/jdruby"
for f in pathname_builtin.rb; do
  cp "$SRCDIR/$f" "$DEST/jdruby/$f"
done
# Bundled gems (base64, ostruct, logger, minitest, ...): CRuby makes them
# requireable through RubyGems at boot. jdruby does not boot RubyGems by default,
# so their lib/ contents are merged in after the stdlib (never overwriting it).
for g in "$REF"/lib/ruby/gems/4.0.0/gems/*/lib; do
  rsync -a --ignore-existing --prune-empty-dirs \
    --include='*/' --include='*.rb' --exclude='*' "$g/" "$DEST/"
done
# Ruby parts of C extensions the reference was built without (psych: the
# reference box has no libyaml headers), from the CRuby source tree.
for d in "$SRCDIR"/ext/psych/lib; do
  rsync -a --ignore-existing --prune-empty-dirs \
    --include='*/' --include='*.rb' --exclude='*' "$d/" "$DEST/"
done
echo "synced $(find "$DEST" -name '*.rb' | wc -l) files into $DEST"
# The reference's own C extensions, compiled unmodified against jdruby's
# include/ (tests/capi/ext.sh -> tools/build_ext.sh), loaded through jdruby-capi.
# Skip with JDRUBY_NO_EXT=1.
if [ "${JDRUBY_NO_EXT:-0}" != 1 ]; then
  ROOT="$(cd "$(dirname "$0")/.." && pwd)"
  EXTSRC="$SRCDIR/ext"
  GEMS="$REF/lib/ruby/gems/4.0.0/gems"
  build() { # <src-dir> <dest .so relative to DEST>
    mkdir -p "$(dirname "$DEST/$2")"
    if bash "$ROOT/tests/capi/ext.sh" "$1" "$DEST/$2" >"$DEST/.build-$(basename "$2").log" 2>&1; then
      echo "built $2"
    else
      echo "FAILED $2 (see $DEST/.build-$(basename "$2").log)"
    fi
  }
  build "$EXTSRC/json/parser" json/ext/parser.so
  build "$EXTSRC/json/generator" json/ext/generator.so
  build "$EXTSRC/date" date_core.so
  bd="$(ls -d "$GEMS"/bigdecimal-*/ext/bigdecimal 2>/dev/null | tail -1)"
  [ -n "$bd" ] && build "$bd" bigdecimal.so
fi
