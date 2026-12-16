#!/usr/bin/env bash
# A small real Rails app exercised end to end under jdruby (runs on the box).
#   bash tools/gem_rails_app.sh            app in $W/app (W default ~/jdruby/railsapp)
# env: JD (binary; its dir goes first on PATH for `#!/usr/bin/env jdruby` binstubs), GEM_HOME
#      (default the gem test home), PORT (default 3571), TMO (per step, default 900),
#      LOAD_SECS (default 30), CLIENT (ruby running the load client, default the reference
#      CRuby so the client does not compete with the measured server for jdruby).
# Steps: rails new (full: propshaft + importmap, no node), bundle install, scaffolds Author +
# Post (validations, has_many/belongs_to), mailer, job, db:migrate, rails routes, rails runner,
# console script from stdin, rails test (model/controller/integration/mailer/job; no system
# tests), server: asset CSS + 30 s mixed GET/POST keep-alive load.
# Measured (wall s, peak RSS MB from /proc/<pid>/status VmHWM): boot (runner "1"), console
# script, load run (server process). The reference CRuby on this box has no psych (no libyaml),
# so it cannot load config/*.yml and cannot boot any Rails app: there is no reference column.
# Output: "ok <step> <secs>" / "FAIL <step> rc=<rc>", then "measure ..." lines; logs in $W/logs/.
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
JD="${JD:-${CARGO_TARGET_DIR:-$ROOT/target}/release/jdruby}"
W="${W:-$HOME/jdruby/railsapp}"; PORT="${PORT:-3571}"; TMO="${TMO:-900}"; LOAD_SECS="${LOAD_SECS:-30}"
CLIENT="${CLIENT:-$HOME/jdruby/ref/bin/ruby}"
export GEM_HOME="${GEM_HOME:-$HOME/jdruby/gems-test/home}" GEM_PATH="${GEM_PATH:-$HOME/jdruby/gems-test/home}"
export JDRUBY_LIB="$ROOT/lib:$HOME/jdruby/stdlib-4.0"
BIN="$(mktemp -d)"; ln -sf "$JD" "$BIN/jdruby"; export PATH="$BIN:$PATH"
APP="$W/app"; L="$W/logs"
rm -rf "$APP" "$L"; mkdir -p "$W" "$L"
FAILS=0
step() { # <name> cmd...
  local n="$1"; shift; local t0=$(date +%s.%N) rc f; f=$(echo "$n" | tr " /()" "____")
  ( cd "${CWD:-$APP}" && timeout "$TMO" "$@" ) > "$L/$f.log" 2>&1 < "${STDIN:-/dev/null}"; rc=$?
  if [ $rc -eq 0 ]; then printf 'ok %s %.1fs\n' "$n" "$(echo "$(date +%s.%N) - $t0" | bc)"
  else FAILS=$((FAILS+1)); echo "FAIL $n rc=$rc"; grep -av "warning:" "$L/$f.log" | grep -av '^\s*from ' | tail -8 | sed 's/^/  /'; fi
  return $rc
}
# measure <name> cmd... : wall seconds + peak RSS (VmHWM of the process, sampled) of cmd in $APP
measure() {
  local n="$1"; shift; local t0=$(date +%s.%N) hwm=0 v pid rc
  ( cd "$APP" && exec "$@" ) > "$L/measure_$n.log" 2>&1 < "${STDIN:-/dev/null}" &
  pid=$!
  while kill -0 $pid 2>/dev/null; do
    v=$(awk '/VmHWM/ {print $2}' /proc/$pid/status 2>/dev/null); [ -n "$v" ] && [ "$v" -gt "$hwm" ] && hwm=$v
    sleep 0.05
  done
  wait $pid; rc=$?
  printf 'measure %s wall %.2fs peak_rss %d MB rc=%d\n' "$n" "$(echo "$(date +%s.%N) - $t0" | bc)" $((hwm / 1024)) $rc
}

CWD="$W" step "rails new" jdruby "$GEM_HOME/bin/rails" new "$APP" --skip-bundle --skip-git --skip-system-test || exit 1
step "bundle install" jdruby "$GEM_HOME/bin/bundle" install || exit 1
step "generate scaffold Author" jdruby bin/rails generate scaffold Author name:string
step "generate scaffold Post" jdruby bin/rails generate scaffold Post title:string body:text author:references
step "generate mailer" jdruby bin/rails generate mailer Notifier welcome
step "generate job" jdruby bin/rails generate job Touch
# app code: validations + association, mailer body, job, memory-store caching, CSS asset
cat > "$APP/app/models/author.rb" <<'RUBY'
class Author < ApplicationRecord
  has_many :posts, dependent: :destroy
  validates :name, presence: true, length: { minimum: 2 }
end
RUBY
cat > "$APP/app/models/post.rb" <<'RUBY'
class Post < ApplicationRecord
  belongs_to :author
  validates :title, presence: true, length: { maximum: 80 }
  def cached_summary
    Rails.cache.fetch([self, "summary"]) { "#{title} by #{author.name}" }
  end
end
RUBY
cat > "$APP/app/mailers/notifier_mailer.rb" <<'RUBY'
class NotifierMailer < ApplicationMailer
  def welcome
    @author = params[:author]
    mail to: "#{@author.name.downcase}@example.com", subject: "Welcome #{@author.name}"
  end
end
RUBY
mkdir -p "$APP/app/views/notifier_mailer"
echo 'Hello <%= @author.name %>' > "$APP/app/views/notifier_mailer/welcome.text.erb"
echo '<p>Hello <%= @author.name %></p>' > "$APP/app/views/notifier_mailer/welcome.html.erb"
cat > "$APP/app/jobs/touch_job.rb" <<'RUBY'
class TouchJob < ApplicationJob
  queue_as :default
  def perform(post_id)
    Post.find(post_id).update!(body: "touched by job")
  end
end
RUBY
echo '.jd-app { color: #123456; }' > "$APP/app/assets/stylesheets/jd.css"
# test-env caching through the memory store (the default there is :null_store)
sed -i 's/config.cache_store = :null_store/config.cache_store = :memory_store/' "$APP/config/environments/test.rb"
# scaffold fixtures/tests need an author for posts and a unique name
cat > "$APP/test/fixtures/authors.yml" <<'YML'
one:
  name: Ann
two:
  name: Bob
YML
cat > "$APP/test/models/post_test.rb" <<'RUBY'
require "test_helper"
class PostTest < ActiveSupport::TestCase
  test "validations" do
    assert_not Post.new(author: authors(:one)).valid?
    assert_not Post.new(title: "x" * 81, author: authors(:one)).valid?
    assert Post.new(title: "ok", author: authors(:one)).valid?
    assert_not Author.new(name: "A").valid?
  end
  test "association and cache" do
    a = authors(:one)
    p = a.posts.create!(title: "Hi")
    assert_includes a.reload.posts.to_a, p
    assert_equal a, p.author
    assert_equal "Hi by Ann", p.cached_summary
    assert_equal "Hi by Ann", Rails.cache.read([p, "summary"])
  end
end
RUBY
cat > "$APP/test/mailers/notifier_mailer_test.rb" <<'RUBY'
require "test_helper"
class NotifierMailerTest < ActionMailer::TestCase
  test "welcome" do
    m = NotifierMailer.with(author: authors(:one)).welcome
    assert_emails(1) { m.deliver_now }
    assert_equal ["ann@example.com"], m.to
    assert_match "Hello Ann", m.text_part.body.to_s
  end
end
RUBY
cat > "$APP/test/jobs/touch_job_test.rb" <<'RUBY'
require "test_helper"
class TouchJobTest < ActiveJob::TestCase
  test "inline job" do
    p = posts(:one)
    perform_enqueued_jobs { TouchJob.perform_later(p.id) }
    assert_equal "touched by job", p.reload.body
  end
end
RUBY
cat > "$APP/test/integration/flow_test.rb" <<'RUBY'
require "test_helper"
class FlowTest < ActionDispatch::IntegrationTest
  test "create author and post, list them" do
    post authors_url, params: { author: { name: "Cy" } }
    a = Author.find_by!(name: "Cy")
    post posts_url, params: { post: { title: "Flow", body: "b", author_id: a.id } }
    assert_redirected_to post_url(Post.last)
    get posts_url
    assert_response :success
    assert_match "Flow", response.body
    post posts_url, params: { post: { title: "", author_id: a.id } }
    assert_response :unprocessable_entity
  end
end
RUBY
step "db:migrate" jdruby bin/rails db:migrate
step "rails routes" bash -c 'jdruby bin/rails routes | grep -q "posts#index" && jdruby bin/rails routes | grep -q "authors#create"'
step "rails runner" jdruby bin/rails runner '
  a = Author.create!(name: "Runner"); p = a.posts.create!(title: "From runner")
  ActiveJob::Base.queue_adapter = :inline
  TouchJob.perform_later(p.id); raise "job" unless p.reload.body == "touched by job"
  ActionMailer::Base.delivery_method = :test
  NotifierMailer.with(author: a).welcome.deliver_now
  raise "mail" unless ActionMailer::Base.deliveries.size == 1
  Rails.cache = ActiveSupport::Cache::MemoryStore.new
  raise "cache" unless p.cached_summary == "From runner by Runner" && Rails.cache.exist?([p, "summary"])
  puts "runner ok #{Post.count}"'
cat > "$L/console_script.rb" <<'RUBY'
a = Author.find_or_create_by!(name: "Console")
3.times { |i| a.posts.create!(title: "console #{i}") }
puts "console posts #{a.posts.count}"
puts Post.where(author: a).order(:id).pluck(:title).inspect
puts Author.includes(:posts).map { |x| [x.name, x.posts.size] }.inspect
RUBY
STDIN="$L/console_script.rb" step "rails console (script on stdin)" jdruby bin/rails console --no-sandbox
grep -a "console posts" "$L/rails_console_(script_on_stdin).log" "$L/rails_console__script_on_stdin_.log" 2>/dev/null | tail -1 | sed 's/^/  /'
step "rails test" jdruby bin/rails test
grep -aE '^[0-9]+ runs' "$L/rails_test.log" 2>/dev/null | tail -1 | sed 's/^/  /'

# measurements (development env, the same app)
measure boot jdruby bin/rails runner 1
STDIN="$L/console_script.rb" measure console_script jdruby bin/rails console --no-sandbox

# server + asset + load
( cd "$APP" && exec jdruby bin/rails server -p "$PORT" -b 127.0.0.1 ) > "$L/server.log" 2>&1 < /dev/null &
SP=$!
step "server up + CSS asset" "$CLIENT" -e '
  require "net/http"; port = ARGV[0].to_i; t = Time.now
  begin; Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/up")); rescue SystemCallError; raise if Time.now - t > 180; sleep 0.5; retry; end
  r = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/posts")); raise "posts #{r.code}" unless r.code == "200"
  css = r.body.scan(%r{href="(/assets/jd-[^"]+\.css)"}).flatten.first or raise "no jd css link"
  c = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}#{css}"))
  raise "css #{c.code}" unless c.code == "200" && c.body.include?("#123456")
  puts "css ok #{css} #{c["content-type"]}"' "$PORT"
cat > "$L/load.rb" <<'RUBY'
# 30 s mixed keep-alive load: 6 client threads, each on one persistent connection, 4 GETs
# (index, show, new, json) per POST (create post through the HTML form with its CSRF token)
require "net/http"
port, secs = ARGV[0].to_i, ARGV[1].to_f
stop = Time.now + secs
stats = Queue.new
author_id = nil
Net::HTTP.start("127.0.0.1", port) do |h|
  r = h.get("/authors/new"); ck = r["set-cookie"].to_s.split(";").first
  tok = r.body[/name="authenticity_token" value="([^"]+)"/, 1]
  r = h.post("/authors", URI.encode_www_form("authenticity_token" => tok, "author[name]" => "Load #{Process.pid}"), { "Cookie" => ck })
  author_id = r["location"][%r{/authors/(\d+)}, 1]
end
ths = 6.times.map do |i|
  Thread.new do
    n = { get: 0, post: 0, bad: 0 }
    Net::HTTP.start("127.0.0.1", port) do |h|
      r = h.get("/posts/new"); ck = r["set-cookie"].to_s.split(";").first
      tok = r.body[/name="authenticity_token" value="([^"]+)"/, 1]
      last = nil
      k = 0
      while Time.now < stop
        k += 1
        if k % 5 == 0
          r = h.post("/posts", URI.encode_www_form("authenticity_token" => tok, "post[title]" => "t#{i}-#{k}", "post[body]" => "b", "post[author_id]" => author_id), { "Cookie" => ck })
          r.code == "302" ? (n[:post] += 1; last = r["location"]) : n[:bad] += 1
          ck = (r["set-cookie"] || ck).split(";").first
        else
          path = [ "/posts", last ? URI(last).path : "/posts", "/posts/new", "/posts.json" ][k % 4]
          r = h.get(path, { "Cookie" => ck })
          r.code == "200" ? n[:get] += 1 : n[:bad] += 1
        end
      end
    end
    stats << n
  rescue => e
    stats << { get: 0, post: 0, bad: 1, err: e.inspect }
  end
end
ths.each(&:join)
all = Array.new(stats.size) { stats.pop }
g, p, b = %i[get post bad].map { |s| all.sum { |x| x[s] } }
puts "load #{secs}s: GET #{g} POST #{p} bad #{b} -> #{format("%.1f", (g + p) / secs)} req/s #{all.map { |x| x[:err] }.compact.first}"
exit(b == 0 ? 0 : 1)
RUBY
hwm0=$(awk '/VmHWM/ {print $2}' /proc/$SP/status 2>/dev/null)
t0=$(date +%s.%N)
step "load ${LOAD_SECS}s mixed GET/POST keep-alive" "$CLIENT" "$L/load.rb" "$PORT" "$LOAD_SECS"
tail -1 "$L/load_${LOAD_SECS}s_mixed_GET_POST_keep-alive.log" 2>/dev/null | sed 's/^/  /'
hwm1=$(awk '/VmHWM/ {print $2}' /proc/$SP/status 2>/dev/null)
rss1=$(awk '/VmRSS/ {print $2}' /proc/$SP/status 2>/dev/null)
printf 'measure load_run wall %.2fs server_peak_rss %d MB (before load %d MB, rss after %d MB)\n' "$(echo "$(date +%s.%N) - $t0" | bc)" $(( ${hwm1:-0} / 1024 )) $(( ${hwm0:-0} / 1024 )) $(( ${rss1:-0} / 1024 ))
kill $SP 2>/dev/null; sleep 2; kill -9 $SP 2>/dev/null
rm -rf "$BIN"
echo "fails: $FAILS"
