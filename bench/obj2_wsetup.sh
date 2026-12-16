#!/usr/bin/env bash
# obj2: private copies of the perf1 apps without image_processing (ruby-vips cannot load on the
# current tree; with it removed ActiveStorage sets VIPS_AVAILABLE=false, as before libvips was installed).
#   bash bench/obj2_wsetup.sh   -> ~/jdruby/obj2-w/{jd,cruby}
set -e
for impl in jd cruby; do
  D=$HOME/jdruby/obj2-w/$impl
  rm -rf "$D"; mkdir -p "$D"
  cp -a $HOME/perf1/apps/$impl/app $HOME/perf1/apps/$impl/db0 "$D"/
  mkdir -p "$D/logs"; cp -a $HOME/perf1/apps/$impl/logs/load.rb "$D/logs/" 2>/dev/null || true
  sed -i '/^gem "image_processing"/d' "$D/app/Gemfile"
  sed -i '/^    image_processing (/,/^      ruby-vips/d; /^  image_processing/d' "$D/app/Gemfile.lock"
  rm -rf "$D/app/tmp/cache/bootsnap"
  grep -c image_processing "$D/app/Gemfile" "$D/app/Gemfile.lock" || true
done
ls $HOME/jdruby/obj2-w/*
