#!/usr/bin/env bash
# baseline-tier (JDRUBY_TIER=1) SIGSEGV: `p [1]` followed by a block whose callee raises
# Errno::EACCES, the rescue building "#{e.class}: #{e.message}".
#   bash tests/gems/repro/std14_sio_segv.sh <jdruby>
B="${1:?bin}"
v() { printf '%s\n' "$@" > /tmp/std14_v.rb; JDRUBY_TIER=1 "$B" /tmp/std14_v.rb > /tmp/std14_v.out 2>&1; echo "rc=$? :: $*" | cut -c1-200; }
H='require "stringio"'
T='def t; yield; rescue => e; "#{e.class}: #{e.message}"; end'
v "$H" "$T" 'p [1]' 'p t { StringIO.new("frozen".freeze, "w") }'
v "$T" 'p [1]' 'p t { File.open("/proc/version", File::WRONLY) }'
v "$T" 'p [1]' 'p t { raise Errno::EACCES }'
v "$T" 'p [1]' 'p t { Dir.mkdir("/proc/std14x") }'
v "$T" 'p [1]' 'p t { Integer("zz") }'
v "$T" 'x = [1]' 'p t { File.open("/proc/version", File::WRONLY) }'
