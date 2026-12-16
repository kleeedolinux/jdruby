#!/usr/bin/env bash
# cmp1: interleaved a/b/c runs of gem_rails_app.sh (a CRuby, b CRuby+YJIT, c JDRuby). Runs on the box.
# usage: bash ~/cmp1/driver.sh <rounds> ; results in ~/cmp1/results/<cfg><round>[.retryN]/
set -u
C="$HOME/cmp1"; R="$C/results"; mkdir -p "$R" "$C/wrap" "$C/run"
printf '#!/bin/sh\nexport PATH=%s/ruby/bin:$PATH\nexec %s/ruby/bin/ruby "$@"\n' "$C" "$C" > "$C/wrap/a_jdruby"
printf '#!/bin/sh\nexport PATH=%s/ruby/bin:$PATH\nexec %s/ruby/bin/ruby --yjit "$@"\n' "$C" "$C" > "$C/wrap/b_jdruby"
chmod +x "$C/wrap/a_jdruby" "$C/wrap/b_jdruby"
JDBIN="$C/jdruby_bin"
run_one() { # cfg tag port
  local cfg="$1" tag="$2" port="$3" out="$R/$2" jd gh
  mkdir -p "$out"
  case "$cfg" in
    a) jd="$C/wrap/a_jdruby"; gh="$C/gems" ;;
    b) jd="$C/wrap/b_jdruby"; gh="$C/gems" ;;
    c) jd="$JDBIN"; gh="$HOME/jdruby/gems-test/home" ;;
  esac
  ( while :; do echo "$(date +%s) $(cut -d' ' -f1-3 /proc/loadavg)" >> "$out/loadavg.txt"; sleep 5; done ) &
  local lp=$!
  echo "$(date +%s) start $tag $(cut -d' ' -f1-3 /proc/loadavg)" > "$out/meta.txt"
  rm -rf "$C/run/$tag"
  JD="$jd" GEM_HOME="$gh" GEM_PATH="$gh" W="$C/run/$tag" PORT="$port" \
    bash "$HOME/jdruby/main/tools/gem_rails_app.sh" > "$out/script.out" 2>&1 < /dev/null
  echo "$(date +%s) end rc=$? $(cut -d' ' -f1-3 /proc/loadavg)" >> "$out/meta.txt"
  kill $lp 2>/dev/null; wait $lp 2>/dev/null
  cp "$C/run/$tag/app/Gemfile.lock" "$out/Gemfile.lock" 2>/dev/null
  mkdir -p "$out/logs"; cp "$C/run/$tag/logs/"*.log "$out/logs/" 2>/dev/null
  pkill -f "$C/run/$tag/app" 2>/dev/null
  rm -rf "$C/run/$tag"
  grep -E '^(ok|FAIL|measure|fails)|runs,|load [0-9]+s' "$out/script.out" > "$out/summary.txt"
}
ROUNDS="${1:-3}"; pn=4100
for r in $(seq 1 "$ROUNDS"); do
  for cfg in ${CFGS:-a b c}; do
    n=0; tag="$cfg$r"
    while :; do
      pn=$((pn+1)); run_one "$cfg" "$tag" "$pn"
      # a run is valid only if every step ran (script prints fails: 0) ; a JDRuby crash is retried
      if grep -q '^fails: 0' "$R/$tag/summary.txt" && grep -q 'measure load_run' "$R/$tag/summary.txt"; then break; fi
      echo "INVALID $tag (see $R/$tag)" >> "$C/driver.log"
      mv "$R/$tag" "$R/$tag.invalid$n"; n=$((n+1))
      [ $n -ge 3 ] && break
      echo "retry $tag" >> "$C/driver.log"
    done
    echo "done $tag $(date)" >> "$C/driver.log"
  done
done
echo ALL_DONE >> "$C/driver.log"
