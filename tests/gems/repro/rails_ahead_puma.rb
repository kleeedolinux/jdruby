# DIAGNOSTIC ONLY (ruby2_keywords workaround as in rails_ahead.rb): the single-file Rails
# app served by puma, one real HTTP request.
require "rails"
require "action_controller/railtie"
ActionDispatch::MiddlewareStack::Middleware.prepend(Module.new do
  def build(app)
    a = args
    return super unless a.last.is_a?(Hash) && !a.last.empty? && a.last.keys.all?(Symbol)
    klass.new(app, *a[0...-1], **a.last, &block)
  end
end)
require "tmpdir"
require "logger"
class PumaApp < Rails::Application
  config.root = Dir.mktmpdir("jdrails")
  config.eager_load = false
  config.logger = Logger.new(nil)
  config.secret_key_base = "s" * 64
  config.hosts.clear
  config.api_only = true
end
class HelloController < ActionController::API
  def index = render(json: { hello: "puma" })
end
Rails.application.initialize!
Rails.application.routes.draw { get "/hello" => "hello#index" }
require "puma"
require "puma/configuration"
require "puma/launcher"
require "net/http"
port = TCPServer.open("127.0.0.1", 0) { |s| s.addr[1] }
conf = Puma::Configuration.new do |c|
  c.bind "tcp://127.0.0.1:#{port}"
  c.app Rails.application
  c.workers 0
  c.threads 1, 2
  c.quiet
  c.log_requests false
end
launcher = Puma::Launcher.new(conf, log_writer: Puma::LogWriter.null)
th = Thread.new { launcher.run }
res = nil
50.times do
  res = Net::HTTP.get_response(URI("http://127.0.0.1:#{port}/hello")) rescue (sleep 0.1; next)
  break
end
p res&.code, res&.body
launcher.stop
th.join(5)
puts "stopped"
