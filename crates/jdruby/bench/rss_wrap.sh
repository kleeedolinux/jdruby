#!/usr/bin/env bash
# cg15: run jdruby under /usr/bin/time, appending "rss=<KB> wall=<s> <args>"
# to $RSSLOG. Usage: JD=crates/jdruby/bench/rss_wrap.sh REAL=<binary> ...
exec /usr/bin/time -f "rss=%MKB wall=%es $*" -a -o "${RSSLOG:-/tmp/jdruby_rss.log}" "${REAL:?REAL=binary}" "$@"
