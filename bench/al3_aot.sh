#!/usr/bin/env bash
# al3: reproduce the cli aot_multi_file_app_isolated test by hand with binary $1 (env $2.. passed to the build)
B=$1; shift
cd ~/jdruby/al3 || exit 1
D=$(mktemp -d)
env "$@" JDRUBY_LIB=$PWD/lib $B build tests/aot/multi/app.rb --with tests/aot/multi/lib -o $D/app > $D/build.log 2>&1; echo "build rc=$?"; tail -3 $D/build.log
mkdir -p $D/run; cd $D/run && env -i "$@" JDRUBY_LLVM_LIB=/nonexistent/libLLVM.so XDG_CACHE_HOME=$D/cache $D/app 2>&1 | head -4
rm -rf $D
