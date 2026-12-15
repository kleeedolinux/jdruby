# DIAGNOSTIC ONLY (ruby2_keywords workaround as in rails_ahead.rb): ActionView ERB rendering
# (inline template and a template file with a local and a helper) and ActiveJob inline.
require "rails"
require "action_controller/railtie"
require "action_view/railtie"
require "active_job/railtie"
ActionDispatch::MiddlewareStack::Middleware.prepend(Module.new do
  def build(app)
    a = args
    return super unless a.last.is_a?(Hash) && !a.last.empty? && a.last.keys.all?(Symbol)
    klass.new(app, *a[0...-1], **a.last, &block)
  end
end)
require "tmpdir"
require "logger"
root = Dir.mktmpdir("jdrails")
Dir.mkdir("#{root}/app"); Dir.mkdir("#{root}/app/views"); Dir.mkdir("#{root}/app/views/pages")
File.write("#{root}/app/views/pages/show.html.erb", "<h1><%= @title %></h1><% 2.times do |i| %><i><%= i %></i><% end %><%= link_to 'home', '/' %>\n")
class ViewApp < Rails::Application
  config.root = root
  config.eager_load = false
  config.logger = Logger.new(nil)
  config.secret_key_base = "s" * 64
  config.hosts.clear
  config.active_job.queue_adapter = :inline
end
class PagesController < ActionController::Base
  def inline = render(inline: "<%= 1 + 1 %>-<%= params[:x] %>")
  def show
    @title = "Hi"
    render :show, layout: false
  end
end
$jobs = []
class HelloJob < ActiveJob::Base
  def perform(x) = $jobs << x
end
Rails.application.initialize!
Rails.application.config.paths["app/views"]
ActionController::Base.prepend_view_path("#{root}/app/views")
Rails.application.routes.draw do
  get "/inline" => "pages#inline"
  get "/show" => "pages#show"
end
req = Rack::MockRequest.new(Rails.application)
r = req.get("/inline?x=y"); p r.status, r.body
r = req.get("/show"); p r.status, r.body
HelloJob.perform_later(7); p $jobs
