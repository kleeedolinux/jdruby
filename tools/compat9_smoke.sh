#!/usr/bin/env bash
# compat9: gem smoke scripts (tools/compat9_smoke/<gem>.rb) under jdruby $1 and CRuby 4.0.9
# (~/cmp1/ruby, the gem home ~/compat9w/gemsx + ~/cmp1/gems); prints SAME/DIFF per gem and
# keeps both outputs in ~/compat9w/logs/smoke/.   bash tools/compat9_smoke.sh <jdruby> [gem...]
B=$1; shift
D="$(cd "$(dirname "$0")" && pwd)/compat9_smoke"
LIB=${LIB:-$(cd "$(dirname "$0")/.." && pwd)/lib}
L=~/compat9w/logs/smoke; mkdir -p $L
G=$HOME/compat9w/gemsx:$HOME/cmp1/gems
gems=${*:-$(cd $D && ls *.rb | sed 's/\.rb$//')}
for g in $gems; do
  W=$(mktemp -d /tmp/compat9_smoke.XXXX)
  (cd $W && GEM_HOME=$HOME/compat9w/gemsx GEM_PATH=$G timeout 300 ~/cmp1/ruby/bin/ruby $D/$g.rb > $L/$g.cruby.txt 2>&1)
  (cd $W && GEM_HOME=$HOME/compat9w/gemsx GEM_PATH=$HOME/compat9w/gems:$G:$HOME/jdruby/stdlib-4.0/gems/4.0.0 JDRUBY_LIB=$LIB:$HOME/jdruby/stdlib-4.0 timeout 300 $B $D/$g.rb 2>&1 | grep -v '^Ignoring .* because its extensions are not built' > $L/$g.jdruby.txt)
  if cmp -s $L/$g.cruby.txt $L/$g.jdruby.txt; then echo "$g SAME ($(wc -l < $L/$g.cruby.txt) lines)"; else echo "$g DIFF"; diff $L/$g.jdruby.txt $L/$g.cruby.txt | head -${DL:-8}; fi
  rm -rf $W
done
