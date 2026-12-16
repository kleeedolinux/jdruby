#!/usr/bin/env bash
# rt19: show that the unit test fails without the visit_slice_carded fix:
# copy the gc crate, put back the old GC_CREM-gated push, run the test there.
set -u
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
T="$HOME/jdruby/rt19-revert"; rm -rf "$T"; mkdir -p "$T"
cp -r "$ROOT/." "$T/"
f="$T/crates/jdruby-gc/src/collect.rs"
python3 -c "
import sys
p=sys.argv[1]; s=open(p).read()
a='''        if dirty {
            self.push_card_rem(l as usize);
        }'''
b='''        if dirty && (*l).flags & GC_CREM == 0 {
            self.push_card_rem(l as usize);
        }'''
assert a in s
s=s.replace(a,b,1)
open(p,'w').write(s)
" "$f"
cd "$T" && cargo test --release -p jdruby-gc carded_trace_records 2>&1 | grep -E "^test |panicked|test result"
cd "$HOME" && rm -rf "$T"
