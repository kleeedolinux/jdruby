#!/usr/bin/env bash
# cg31: shared objects mapped after `rails runner` boot, jd vs CRuby (YJIT build).
#   bash bench/cg31_libs.sh <jdruby> <out>
B="$1"; O="$2"
SLOT="${SLOT:-$(cd "$(dirname "$0")/.." && pwd)}"
A="$HOME/cg31b/app-jd"
BIN="$(mktemp -d)"; ln -sf "$B" "$BIN/jdruby"
S='m = File.read("/proc/self/smaps"); cur = nil; h = Hash.new(0); m.each_line { |l| if l =~ /^[0-9a-f]+-[0-9a-f]+ \S+ \S+ \S+ \S+\s*(\S*)/ then cur = $1 elsif l =~ /^Rss:\s+(\d+)/ then h[cur] += $1.to_i end }; h.sort_by { |k, v| -v }.each { |k, v| puts "#{v} #{k}" }'
cd "$A/app" || exit 1
( export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home" PATH="$BIN:$PATH" JDRUBY_LIB="$SLOT/lib:$HOME/jdruby/stdlib-4.0"
  timeout 300 jdruby bin/rails runner "$S" > "$O.jd" 2>&1 )
A2="$HOME/perf1/apps/cruby"
[ -d "$A2/app" ] && ( cd "$A2/app" && GEM_HOME="$HOME/cmp1/gems" GEM_PATH="$HOME/cmp1/gems" PATH="$HOME/cmp1/ruby/bin:$PATH" timeout 300 bin/rails runner "$S" > "$O.cr" 2>&1 )
rm -rf "$BIN"
echo "jd: $(grep -c '\.so' "$O.jd") libs, cruby: $(grep -c '\.so' "$O.cr" 2>/dev/null) libs"
