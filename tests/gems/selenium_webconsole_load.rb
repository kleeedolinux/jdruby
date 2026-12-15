# Load-only smoke: selenium-webdriver and web-console (bindex C ext over the capi
# TracePoint API). Expected: selenium 4.55.0 / bindings [Binding] / web-console loaded
require "selenium-webdriver"
puts "selenium #{Selenium::WebDriver::VERSION}"
require "bindex"
def raiser = raise("x")
begin
  raiser
rescue => e
  puts "bindings #{e.bindings.map(&:class).uniq.inspect}"
end
require "rails"
require "web_console"
puts "web-console loaded"
