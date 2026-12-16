#!/usr/bin/env bash
# compat6: private gem home ~/compat6w/gems (copy of the shared home, never written back),
# extensions rebuilt with the frozen binary $B and its headers.
#   bash tools/compat6_home.sh <frozen dir> [gem...]   (default gem: nio4r)
F=${1:-~/jdruby/compat5-bin5}; shift
H=~/compat6w/gems
mkdir -p ~/compat6w
[ -d $H ] || cp -a ~/jdruby/gems-test/home $H
find $H/gems -name '*.so' -path '*/lib/*' -delete
export GEM_HOME=$H GEM_PATH=$H JDRUBY_LIB=$F/lib:$HOME/jdruby/stdlib-4.0 JDRUBY_INCLUDE=$F/include
for g in ${@:-nio4r}; do
  timeout 1200 $F/jdruby $F/tests/gems/gem.rb pristine $g --extensions 2>&1 | tail -5
done
find $H/extensions/x86_64-unknown -name '*.so' -newer $F/jdruby | head -50
