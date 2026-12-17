#!/usr/bin/env bash
# compat9: per-file summary of ruby/spec dirs with the slot binary (or $B) vs CRuby (cwd = slot).
#   bash tools/compat9_specdir.sh core/io library/coverage ...   -> lines "file jd: F/E cr: F/E"
B=${B:-$CARGO_TARGET_DIR/release/jdruby}
export JDRUBY_LIB=$PWD/lib:$HOME/jdruby/stdlib-4.0
cd ~/jdruby/ext/spec || exit 1
sum() { grep -aoE '[0-9]+ examples?, [0-9]+ expectations?, [0-9]+ failures?, [0-9]+ errors?' | tail -1 | awk '{print $1"ex "$5"F "$7"E"}'; }
for d in "$@"; do
  for f in $(find "$d" -name '*_spec.rb' | sort); do
    j=$(timeout ${TMO:-120} $B -O0 ~/jdruby/ext/mspec/bin/mspec-run "$f" 2>&1 | sum)
    if [ -n "${NOREF:-}" ]; then r="-"; else r=$(timeout ${TMO:-120} ~/jdruby/ref/bin/ruby ~/jdruby/ext/mspec/bin/mspec-run "$f" 2>&1 | sum); fi
    [ "$j" != "$r" ] && echo "$f jd: ${j:-none} cr: ${r:-none}"
  done
done
echo SPECDIR_DONE
