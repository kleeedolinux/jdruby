#!/usr/bin/env bash
# jdruby panics (env.rs unwrap) when any argv element is not UTF-8; CRuby prints ["\xA7A"].
# ruby/spec language/magic_comment_spec (54 examples) runs `ruby -e "<big5 bytes>"`.
B=${1:-jdruby}
"$B" -e "$(printf '# encoding: big5\np "\xa7A".bytes')"
"$B" -e 'p ARGV.map(&:bytes)' "$(printf '\xff')"
