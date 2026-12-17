#!/usr/bin/env bash
# compat10: per-file ruby/spec summary, $B (default slot binary) vs CRuby, cwd = slot.
# Prints only files whose "ex F E" differ, then the totals.  -O0 like rubyspec.py.
#   bash tools/compat10_cmp.sh library/stringio core/time/new_spec.rb ...
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
export JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0
cd ~/jdruby/ext/spec || exit 1
sum() { grep -aoE '[0-9]+ examples?, [0-9]+ expectations?, [0-9]+ failures?, [0-9]+ errors?' | tail -1 | awk '{print $1"ex "$5"F "$7"E"}'; }
tj=0; tc=0
for d in "$@"; do
  for f in $(if [ -d "$d" ]; then find "$d" -name '*_spec.rb' | sort; else echo "$d"; fi); do
    j=$(timeout ${TMO:-120} $B -O0 ~/jdruby/ext/mspec/bin/mspec-run "$f" 2>&1 | sum)
    r=$(timeout ${TMO:-120} ~/jdruby/ref/bin/ruby ~/jdruby/ext/mspec/bin/mspec-run "$f" 2>&1 | sum)
    [ "$j" != "$r" ] && echo "$f jd: ${j:-none} cr: ${r:-none}"
    tj=$((tj + $(echo "$j" | awk -F'[a-zA-Z ]+' '{print $2+$3}'))); tc=$((tc + $(echo "$r" | awk -F'[a-zA-Z ]+' '{print $2+$3}')))
  done
done
echo "CMP_DONE jd F+E $tj cr F+E $tc"
