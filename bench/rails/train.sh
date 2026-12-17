#!/usr/bin/env bash
# Training command for tools/pgo.sh. Exercise the generated app's tests and
# read-only author routes, leaving the six-client mixed posts load for measurement.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -a "${RAILS_FIXTURE:-$HOME/perf1/apps/jd}" "$work/fixture"
cd "$work/fixture/app"
export GEM_HOME="$HOME/jdruby/gems-test/home" GEM_PATH="$HOME/jdruby/gems-test/home"
export JDRUBY_LIB="$root/lib:$HOME/jdruby/stdlib-4.0" XDG_CACHE_HOME="$work/cache"
ln -s "${JD:?set JD to the instrumented binary}" "$work/jdruby"
export PATH="$work:$PATH"
unset PERF1_CTL
jdruby bin/rails test
jdruby bin/rails runner '
  require "rack/mock"
  client = ::Rack::MockRequest.new(::Rails.application)
  paths = %w[/authors /authors/new /authors.json /up]
  1200.times do |i|
    path = paths[i % paths.size]
    response = client.get(path, "HTTP_HOST" => "127.0.0.1")
    raise "#{path} returned #{response.status}" unless response.status == 200
  end
'
