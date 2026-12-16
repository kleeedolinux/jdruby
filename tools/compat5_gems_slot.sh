#!/usr/bin/env bash
# compat5: rerun selected gem suites (CRuby + JDRuby, fixed SEED) with the slot binary and list
# the JDRuby-only failures. Logs ~/jdruby/compat5-logs/gems_slot.   bash tools/compat5_gems_slot.sh gem...
export SEED=${SEED:-7} GEMLOG=~/jdruby/compat5-logs/gems_slot ROOT_LIB=$PWD/lib JD=${JD:-$CARGO_TARGET_DIR/release/jdruby} TMO=${TMO:-900}
G=tools/gem_suite_compat2.sh
for g in "$@"; do
  case $g in
    sqlite3) bash $G sqlite3 https://github.com/sparklemotion/sqlite3-ruby v2.10.2 minitest "test/test_*.rb" test ;;
    oj) bash $G oj https://github.com/ohler55/oj v3.17.8 minitest "test/test_*.rb" test ;;
    msgpack) bash $G msgpack https://github.com/msgpack/msgpack-ruby v1.8.7 rspec spec ;;
    nio4r) bash $G nio4r https://github.com/socketry/nio4r v2.7.5 rspec spec ;;
    bcrypt) bash $G bcrypt https://github.com/bcrypt-ruby/bcrypt-ruby v3.1.22 rspec spec ;;
  esac 2>&1 | grep rc=
  L=$GEMLOG
  for w in cruby jdruby; do
    { grep -a -A1 "^ *[0-9]*) \(Failure\|Error\):" $L/$g.$w.log | grep -aoE "^[A-Za-z_:]+#[A-Za-z_0-9?!]+"; grep -a "^rspec " $L/$g.$w.log | sed "s/ #.*//"; } | sort -u > /tmp/c5gs_$w.txt
  done
  echo "$g JDRuby-only: $(comm -13 /tmp/c5gs_cruby.txt /tmp/c5gs_jdruby.txt | tr '\n' ' ')"
done
