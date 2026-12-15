# Single-file Rails app exercised step by step through Rack::MockRequest, then over puma.
# Prints "ok <step>" / "FAIL <step>: ..." for each step; prerequisite steps (step!) stop the
# run, the others continue, so the status file can record exactly what works.
require "tmpdir"
require "logger"
require "fileutils"
$stdout.sync = true
$fails = 0
def step(n, fatal: false)
  r = yield
  puts "ok #{n}"
  r
rescue Exception => e
  $fails += 1
  puts "FAIL #{n}: #{e.class}: #{e.message.lines.first&.chomp}"
  puts e.backtrace.to_a.first(8).map { "  " + _1.sub(%r{^.*/gems/}, "gems/") }
  exit 1 if fatal
  nil
end
def step!(n, &b) = step(n, fatal: true, &b)

ROOT = Dir.mktmpdir("jdrails")
FileUtils.mkdir_p("#{ROOT}/app/views/layouts")
FileUtils.mkdir_p("#{ROOT}/app/views/pages")
FileUtils.mkdir_p("#{ROOT}/app/views/notifier")
FileUtils.mkdir_p("#{ROOT}/config/locales")
File.write("#{ROOT}/app/views/layouts/application.html.erb", "<html><title><%= yield :title %></title><body><%= yield %></body></html>\n")
File.write("#{ROOT}/app/views/pages/index.html.erb", "<% content_for :title, \"T\" %><h1><%= t(\"hello\") %></h1><%= render partial: \"item\", collection: @items, as: :item %><%= shout(\"x\") %><% [1, 2].each do |i| %>[<%= i %>]<% end %><%= link_to \"home\", \"/\" %>\n")
File.write("#{ROOT}/app/views/pages/_item.html.erb", "<li><%= item %></li>")
File.write("#{ROOT}/app/views/notifier/welcome.text.erb", "Hi <%= @name %>\n")
File.write("#{ROOT}/config/locales/en.yml", "en:\n  hello: \"Hello from YAML\"\n")
File.write("#{ROOT}/config/locales/de.yml", "de:\n  hello: \"Hallo\"\n")

step!("require rails") { require "rails" }
step!("require railties") do
  require "action_controller/railtie"
  require "action_view/railtie"
  require "active_job/railtie"
  require "action_mailer/railtie"
end
step!("define application") do
  class SmokeApp < Rails::Application
    config.root = ROOT
    config.eager_load = false
    config.logger = Logger.new(nil)
    config.log_level = :fatal
    config.secret_key_base = "s" * 64
    config.hosts.clear
    config.active_job.queue_adapter = :inline
    config.action_mailer.delivery_method = :test
    config.cache_store = :memory_store
    config.i18n.load_path += Dir["#{ROOT}/config/locales/*.yml"]
    # RAILS_DEBUG=1: errors propagate out of the app (see the real exception of a 500)
    config.action_dispatch.show_exceptions = ENV["RAILS_DEBUG"] ? :none : :all
    config.consider_all_requests_local = false
  end
end
step!("define controllers") do
  module ApplicationHelper
    def shout(s) = s.upcase + "!"
  end
  class ApiController < ActionController::API
    def index = render(json: { hello: "world", n: params[:n] })
    def show = render(plain: "id=#{params[:id]}")
    def boom = raise("boom")
    def create = render(json: { got: params.require(:item).permit(:name).to_h })
  end
  class PagesController < ActionController::Base
    helper ApplicationHelper
    layout "application"
    protect_from_forgery with: :exception
    def index
      @items = %w[a b]
      render
    end
    def go = redirect_to("/pages")
    def count
      session[:n] = (session[:n] || 0) + 1
      cookies[:plain] = "c#{session[:n]}"
      render plain: "n=#{session[:n]}"
    end
    def form = render(plain: form_authenticity_token)
    def post_form = render(plain: "posted")
  end
end
step!("initialize!") { Rails.application.initialize! }
step!("routes") do
  Rails.application.routes.draw do
    get "/hello" => "api#index"
    get "/items/:id" => "api#show"
    get "/boom" => "api#boom"
    post "/items" => "api#create"
    get "/pages" => "pages#index"
    get "/go" => "pages#go"
    get "/count" => "pages#count"
    get "/form" => "pages#form"
    post "/form" => "pages#post_form"
  end
end
req = Rack::MockRequest.new(Rails.application)
step("GET /hello (JSON, query param)") { r = req.get("/hello?n=3"); p r.status, r.body, r.headers["content-type"] }
step("GET /items/42 (path param)") { r = req.get("/items/42"); p r.status, r.body }
step("GET /nope (404)") { p req.get("/nope").status }
step("GET /boom (500)") { p req.get("/boom").status }
step("POST /items (JSON body, strong params)") do
  r = req.post("/items", input: '{"item":{"name":"n1","x":1}}', "CONTENT_TYPE" => "application/json")
  p r.status, r.body
end
step("GET /pages (layout, partial collection, helper, ERB block, i18n)") { r = req.get("/pages"); p r.status, r.body }
step("GET /go (redirect)") { r = req.get("/go"); p r.status, r.headers["location"] }
step("cookie session x2") do
  r = req.get("/count")
  c = r.headers["set-cookie"]
  c = c.join("\n") if c.is_a?(Array)
  jar = c.lines.map { _1.split(";").first }.join("; ")
  r2 = req.get("/count", "HTTP_COOKIE" => jar)
  p r.body, r2.body, c.include?("_smoke_app_session") || c.include?("session")
end
step("CSRF token / forgery protection") do
  r = req.get("/form")
  c = r.headers["set-cookie"]
  c = c.join("\n") if c.is_a?(Array)
  jar = c.to_s.lines.map { _1.split(";").first }.join("; ")
  tok = r.body
  p tok.size > 20
  p req.post("/form").status # no token: InvalidAuthenticityToken -> 422
  p req.post("/form", "HTTP_COOKIE" => jar, params: { authenticity_token: tok }).then { [_1.status, _1.body] }
end
step("I18n locale YAML") { p I18n.t("hello"), I18n.t("hello", locale: :de) }
step("ActiveSupport::Cache memory store") do
  Rails.cache.write("k", [1, 2])
  p Rails.cache.read("k"), Rails.cache.fetch("z") { 42 }, Rails.cache.fetch("z")
end
step("Rails.logger") { p Rails.logger.class.name, Rails.logger.respond_to?(:info) }
step("ActiveJob inline") do
  class HelloJob < ActiveJob::Base
    def perform(x) = ($job = x * 2)
  end
  HelloJob.perform_later(21)
  p $job
end
MAILER = lambda do
  eval <<~RB, TOPLEVEL_BINDING
    class Notifier < ActionMailer::Base
      default from: "a@example.com"
      def welcome(name)
        @name = name
        attachments["note.txt"] = "attached é"
        mail(to: "b@example.com", subject: "Hi é") do |format|
          format.text { render plain: "Hello \#{name}" }
          format.html { render html: "<b>Hello \#{name}</b>".html_safe }
        end
      end
    end
  RB
  m = Notifier.welcome("Bob")
  p m.subject, m.to, m.multipart?, m.parts.size, m.attachments.map(&:filename)
  p m.text_part.body.decoded, m.html_part.body.decoded
  p m[:subject].encoded.include?("=?UTF-8?"), m.attachments.first.decoded
  m.deliver_now
  p ActionMailer::Base.deliveries.size, ActionMailer::Base.deliveries.last.to_s.include?("Content-Type: multipart/mixed")
end
step("runner-style script (Rails.application, Rails.env, Rails.root)") { p Rails.env, Rails.root.to_s == ROOT, Rails.application.class.name }
step("puma over a real socket") do
  require "puma"
  require "puma/configuration"
  require "puma/launcher"
  require "socket"
  require "net/http"
  port = TCPServer.open("127.0.0.1", 0) { _1.addr[1] }
  conf = Puma::Configuration.new do |c|
    c.bind "tcp://127.0.0.1:#{port}"
    c.app Rails.application
    c.threads 1, 2
    c.workers 0
    c.quiet
    c.log_requests false
  end
  launcher = Puma::Launcher.new(conf, log_writer: Puma::LogWriter.null)
  th = Thread.new { launcher.run }
  body = nil
  50.times do
    sleep 0.1
    begin
      body = Net::HTTP.get(URI("http://127.0.0.1:#{port}/hello?n=7"))
      break
    rescue Errno::ECONNREFUSED
    end
  end
  p body
  launcher.stop
  th.join(5)
end
# last: loading the mail gem crashed jdruby (repro/big_array_literal.rb)
step("ActionMailer build + deliver (test)", &MAILER)
step("ActionCable load + channel + server config") do
  require "action_cable"
  class ChatChannel < ActionCable::Channel::Base
    def subscribed = stream_from("chat")
    def speak(data) = ActionCable.server.broadcast("chat", data)
  end
  srv = ActionCable::Server::Base.new
  srv.config.cable = { "adapter" => "async" }
  p ChatChannel.action_methods.to_a.sort, srv.config.cable["adapter"], ActionCable::VERSION::STRING
  p srv.pubsub.class.name
end
step("ActiveStorage load + disk service upload/download") do
  require "active_storage"
  require "active_storage/service/disk_service"
  svc = ActiveStorage::Service::DiskService.new(root: "#{ROOT}/storage")
  data = "hello storage"
  svc.upload("k1", StringIO.new(data), checksum: OpenSSL::Digest::MD5.base64digest(data))
  p svc.exist?("k1"), svc.download("k1"), svc.download_chunk("k1", 0..4)
  svc.delete("k1")
  p svc.exist?("k1")
end
puts "fails: #{$fails}"
