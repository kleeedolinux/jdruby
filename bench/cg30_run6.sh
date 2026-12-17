#!/usr/bin/env bash
# cg30: CRuby rails app (once) + rails test CRuby/YJIT/jd rounds + jd perf profile.
cd "$(dirname "$0")/.." || exit 1
B="${1:-$HOME/cg30b/b5/jdruby}"
C=$HOME/cmp1
if [ ! -d $HOME/cg30b/railsapp_cr/app ]; then
  JD="$C/wrap/a_jdruby" GEM_HOME="$C/gems" GEM_PATH="$C/gems" W=$HOME/cg30b/railsapp_cr PORT=28340 bash tools/gem_rails_app.sh > $HOME/cg30b/railsapp_cr.log 2>&1
fi
{
bash tools/quiet.sh env W=$HOME/cg30b/railsapp_cr bash bench/cg30_rtest.sh cruby $C/ruby/bin/ruby $HOME/cg30b/rt_cr 3
bash tools/quiet.sh env W=$HOME/cg30b/railsapp2 bash bench/cg30_rtest.sh jd "$B" $HOME/cg30b/rt_jd 3
} > $HOME/cg30b/rt6.txt 2>&1
echo done > $HOME/cg30b/run6.done; exit 0
cd $HOME/cg30b/railsapp2/app || exit 1
D="$(mktemp -d)"; ln -sf "$B" "$D/jdruby"
PATH="$D:$PATH" GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" JDRUBY_LIB="$OLDPWD/lib:$HOME/jdruby/stdlib-4.0" JDRUBY_PERFMAP=1 \
  bash "$OLDPWD/tools/quiet.sh" perf record -F 4000 -g -o $HOME/cg30b/rt_jd.perf jdruby bin/rails test > $HOME/cg30b/rt_perf.log 2>&1
perf report -i $HOME/cg30b/rt_jd.perf --no-children --sort symbol --stdio 2>/dev/null | grep -E "^ +[0-9]" | head -50 > $HOME/cg30b/rt_jd.top
perf report -i $HOME/cg30b/rt_jd.perf --no-children --sort comm,dso --stdio 2>/dev/null | grep -E "^ +[0-9]" | head -20 > $HOME/cg30b/rt_jd.dso
echo done > $HOME/cg30b/run6.done
