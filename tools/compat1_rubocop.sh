#!/usr/bin/env bash
# compat1: run rubocop (gem home of the Rails suites) on a small file under jdruby and CRuby
B=${B:-$HOME/jdruby/compat1-bin/jdruby}
D=$(mktemp -d /tmp/compat1_rc.XXXX)
cd "$D" || exit 1
printf '%s\n' '# frozen_string_literal: true' '' 'module Foo' '  def self.bar(a, b)' '    a + b' '  end' 'end' > foo.rb
printf '%s\n' 'AllCops:' '  NewCops: enable' '  SuggestExtensions: false' > .rubocop.yml
G=$HOME/jdruby/gems-test/home
RC=$(ls -d $G/gems/rubocop-1* | tail -1)/exe/rubocop
echo "rubocop: $RC"
GEM_HOME=$G GEM_PATH=$G JDRUBY_LIB=$HOME/jdruby/compat1/lib:$HOME/jdruby/stdlib-4.0 timeout 300 "$B" "$RC" --cache false foo.rb > jd.txt 2>&1; echo "jd rc=$?"; tail -${N:-15} jd.txt
GEM_HOME=$G GEM_PATH=$G timeout 300 ~/cmp1/ruby/bin/ruby "$RC" --cache false foo.rb > ref.txt 2>&1; echo "ref rc=$?"; tail -5 ref.txt
cd /; rm -rf "$D"
