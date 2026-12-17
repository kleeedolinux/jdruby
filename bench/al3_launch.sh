#!/usr/bin/env bash
# al3: start a long job from a frozen copy of the slot. bash bench/al3_launch.sh TAG BIN <script under bench/> args...
TAG=$1; BIN=$2; S=$3; shift 3
F=$HOME/al3w/frz-$TAG
rm -rf $F; mkdir -p $F; cp -a $HOME/jdruby/al3/. $F/
cp "$BIN" $HOME/al3w/jd_$TAG
cd $HOME/al3w
SLOT=$F BIN=$HOME/al3w/jd_$TAG nohup bash $F/bench/$S "$@" > $HOME/al3w/$TAG.txt 2>&1 < /dev/null &
echo "started $TAG pid $! md5 $(md5sum $HOME/al3w/jd_$TAG | cut -c1-8)"
