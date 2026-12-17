#!/usr/bin/env bash
# al3: final measurement on frozen ~/al3w/frz-f1: fixed-count objects (no quiet lane) + 3 lane rounds.
F=$HOME/al3w/frz-f1
OFF="JDRUBY_HASH_SMALL=8 JDRUBY_SPLAT_LEAD=0 JDRUBY_INTERP_FROZEN=0 JDRUBY_SHARED_TO_S=0 JDRUBY_SYM_AFFIX=0 JDRUBY_LIT_FREEZE=0 JDRUBY_SUB_FROZEN_LAZY=0 JDRUBY_ARY_HASH_NODUP=0 JDRUBY_SSL_CIPHER_FAST=0 JDRUBY_SPECIALS_DIRECT=0 JDRUBY_FSTR_UNIFY=0 JDRUBY_MD_STR_SPAN=0"
echo "=== fixed count"
FIXED=1 NOQ=1 CRUBY=1 bash $F/bench/al3_ab.sh $F/jdruby $F/lib 1 "$OFF"
echo "=== lane, time-based 20+20 s"
bash $F/bench/al3_ab.sh $F/jdruby $F/lib 3 "$OFF"
echo FINAL_DONE
