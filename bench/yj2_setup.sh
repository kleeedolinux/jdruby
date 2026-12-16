#!/bin/bash
# yj2: copy the slot binary, build own Rails apps (jd + cruby)
cd ~/jdruby/yj2 || exit 1
mkdir -p ~/yj2/bin
cp $CARGO_TARGET_DIR/release/jdruby ~/yj2/bin/jdruby
export JD=~/yj2/bin/jdruby JDRUBY_LIB=~/jdruby/yj2/lib:$HOME/jdruby/stdlib-4.0
PORT=3871 timeout 2400 bash bench/rails/setup.sh jd ~/yj2/jd > ~/yj2/setup_jd.log 2>&1; echo "jd setup rc=$?"; grep -E "fails:" ~/yj2/setup_jd.log
unset JD
[ -d ~/yj2/cruby/app ] || { PORT=3872 timeout 2400 bash bench/rails/setup.sh cruby ~/yj2/cruby > ~/yj2/setup_cr.log 2>&1; echo "cruby setup rc=$?"; grep -E "fails:" ~/yj2/setup_cr.log; }
