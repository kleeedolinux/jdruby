#!/usr/bin/env bash
# The `rails new` flow under jdruby (runs on the box; jd only: the reference cannot install gems).
#   tools/gem_rails_new.sh [minimal|full]      app in $W/demo-<kind> (W default ~/jdruby/railsnew)
# env: JD (binary; its directory is put first on PATH so `#!/usr/bin/env jdruby` binstubs work),
#      GEM_HOME (default the gem test home), PORT (default 3567), TMO (per step, default 900).
# Prints "ok <step> <secs>" / "FAIL <step> rc=<rc>" + the log tail; logs in $W/logs-<kind>/.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
KIND="${1:-minimal}"
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
W="${W:-$HOME/jdruby/railsnew}"; PORT="${PORT:-3567}"; TMO="${TMO:-900}"
export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"; export PATH="$BIN:$PATH"
APP="$W/demo-$KIND"; L="$W/logs-$KIND"
rm -rf "$APP" "$L"; mkdir -p "$W" "$L"
step() { # <name> cmd...
  local n="$1"; shift; local t0=$(date +%s.%N) rc f; f=$(echo "$n" | tr " /()" "____")
  ( cd "${CWD:-$APP}" && timeout "$TMO" "$@" ) > "$L/$f.log" 2>&1 < /dev/null; rc=$?
  if [ $rc -eq 0 ]; then printf 'ok %s %.1fs\n' "$n" "$(echo "$(date +%s.%N) - $t0" | bc)"
  else echo "FAIL $n rc=$rc"; grep -av "warning:" "$L/$f.log" | grep -av '^\s*from ' | tail -8 | sed 's/^/  /'; fi
  return $rc
}
if [ "$KIND" = minimal ]; then OPTS=(--minimal); else OPTS=(); fi  # full: propshaft + importmap (no node)
CWD="$W" step "rails new" jdruby "$GEM_HOME/bin/rails" new "$APP" "${OPTS[@]}" --skip-bundle --skip-git || exit 1
step "bundle install" jdruby "$GEM_HOME/bin/bundle" install || exit 1
step "bin/rails about" jdruby bin/rails about
step "bin/rails routes" jdruby bin/rails routes
step "bin/rails runner" jdruby bin/rails runner 'puts Rails.env'
step "generate scaffold" jdruby bin/rails generate scaffold Post title:string body:text
step "db:migrate" jdruby bin/rails db:migrate
# Rails.application.credentials: encrypt (credentials:edit through a scripted EDITOR), decrypt in a runner
step "credentials round trip" bash -c 'EDITOR="jdruby -e \"File.write(ARGV[0], File.read(ARGV[0]) + 10.chr + %q(jd_secret: 42) + 10.chr)\"" jdruby bin/rails credentials:edit && jdruby bin/rails runner "raise %q(no secret) unless Rails.application.credentials.jd_secret == 42; puts :credentials_ok"'
step "bin/rails routes (posts)" bash -c 'jdruby bin/rails routes | grep -q "posts#index"'
step "bin/rails test" jdruby bin/rails test
grep -aE '^[0-9]+ runs' "$L/bin_rails_test.log" 2>/dev/null | tail -1 | sed 's/^/  /'
( cd "$APP" && exec jdruby bin/rails server -p "$PORT" -b 127.0.0.1 ) > "$L/server.log" 2>&1 < /dev/null &
SP=$!
step "server GET/POST /posts" jdruby -e '
  require "net/http"; port = ARGV[0].to_i; t = Time.now
  begin; Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/up")); rescue SystemCallError; raise if Time.now - t > 120; sleep 0.5; retry; end
  h = Net::HTTP.new("127.0.0.1", port)
  r = h.get("/posts"); puts "GET /posts #{r.code}"; raise "GET #{r.code}" unless r.code == "200"
  tok = r.body[/name="csrf-token" content="([^"]+)"/, 1]
  ck = r["set-cookie"].to_s.split(";").first
  r = h.get("/posts/new", { "Cookie" => ck }); ck = (r["set-cookie"] || ck).split(";").first
  tok = r.body[/name="authenticity_token" value="([^"]+)"/, 1] || tok
  r = h.post("/posts", URI.encode_www_form("authenticity_token" => tok, "post[title]" => "Hello", "post[body]" => "From jdruby"),
             { "Cookie" => ck, "Content-Type" => "application/x-www-form-urlencoded" })
  puts "POST /posts #{r.code} -> #{r["location"]}"; raise "POST #{r.code}" unless r.code == "302"
  r = h.get(URI(r["location"]).path, { "Cookie" => ck }); puts "GET show #{r.code} #{r.body.include?("From jdruby")}"
  if File.exist?("app/views/posts/index.json.jbuilder") # --minimal skips jbuilder: /posts.json is a 406 there
    r = h.get("/posts.json"); puts r.body; raise "json" unless r.body.include?("Hello")
  end' "$PORT"
cat "$L/server_GET_POST__posts.log" 2>/dev/null | grep -v warning | tail -4 | sed 's/^/  /'
kill $SP 2>/dev/null; sleep 1; kill -9 $SP 2>/dev/null
rm -rf "$BIN"
