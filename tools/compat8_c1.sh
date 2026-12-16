#!/usr/bin/env bash
# compat8: gate + crash campaign on frozen ~/compat8w/bin$1 (logs ~/compat8w/logs/c1-$1/).
#   nohup bash tools/compat8_c1.sh <N> <runs> <parallel> > /dev/null 2>&1 &
N=$1; RUNS=${2:-300}; P=${3:-6}
F=~/compat8w/bin$N
L=~/compat8w/logs/c1-$N; mkdir -p $L
export JDRUBY_LIB=$F/lib
{
  echo "binary: $(md5sum $F/jdruby) load $(cut -d' ' -f1-3 /proc/loadavg)"
  (cd $F && OUT=$HOME/compat8w/camp$N JD=$F/jdruby LIBDIR=$F/lib bash tools/crash_campaign.sh app_flow $RUNS $P) > $L/campaign.log 2>&1
  echo "campaign done $(date)"
  (cd $F && bash tools/compat6_gate.sh $F) > $L/gate.log 2>&1
  echo "gate done $(date)"
} > $L/progress.txt 2>&1
echo DONE >> $L/progress.txt
