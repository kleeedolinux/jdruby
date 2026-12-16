#!/usr/bin/env bash
# perf1: interleaved boot + test rounds (box). bash perf1_boot.sh <rounds>
cd ~/perf1
for r in $(seq 1 "$1"); do
  for c in cruby "cruby_nocache:DISABLE_BOOTSNAP_COMPILE_CACHE=1" jd "jd_y3:JDRUBY_GC_YOUNG_US=3000" "jd_tier0:JDRUBY_TIER=0" "jd_tier0_y3:JDRUBY_TIER=0 JDRUBY_GC_YOUNG_US=3000"; do
    n="${c%%:*}"; e=""; [ "$n" != "$c" ] && e="${c#*:}"
    impl=jd; case "$n" in cruby*) impl=cruby ;; esac
    for m in boot test; do echo "$n r$r $(env $e bash bench/rails/run.sh $impl $m | grep ^result)"; done
  done
done
echo BOOT_DONE
