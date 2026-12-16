#!/usr/bin/env bash
# al1: frames walked per first_clean_frame, JDRuby vs CRuby (not a timing run). bash bench/al1_probe.sh BIN
SLOT=${SLOT:-$HOME/jdruby/al1}
B=$1
mkdir -p ~/al1w/probe
for impl in jd cruby; do
  if [ $impl = jd ]; then W=$HOME/al1w/apps/jd; else W=$HOME/al1w/apps/cruby; [ -d $W/app ] || { mkdir -p ~/al1w/apps; cp -a ~/yj8w/apps/cruby ~/al1w/apps/ 2>/dev/null || cp -a ~/perf1/apps/cruby ~/al1w/apps/; }; fi
  cp $SLOT/bench/al1_probe.rb $W/app/config/initializers/zz_al1_probe.rb
  P=$((27900 + RANDOM % 90))
  timeout 600 env W=$W JD=$B JDRUBY_LIB=$SLOT/lib:$HOME/jdruby/stdlib-4.0 PORT=$P OUT=$HOME/al1w/probe/$impl bash $SLOT/bench/rails/run.sh $impl server 5 5 2>&1 | grep -a '^result'
  grep -a AL1PROBE ~/al1w/probe/$impl/server.log
  rm -f $W/app/config/initializers/zz_al1_probe.rb
done
