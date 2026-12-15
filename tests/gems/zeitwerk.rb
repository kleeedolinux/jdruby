require "zeitwerk"
require "tmpdir"
Dir.mktmpdir do |d|
  Dir.mkdir("#{d}/my_app")
  File.write("#{d}/my_app/foo_bar.rb", "module MyApp; class FooBar; def hi = :hi; end; end\n")
  File.write("#{d}/my_app.rb", "module MyApp; end\n")
  File.write("#{d}/html_parser.rb", "class HTMLParser; end\n")
  loader = Zeitwerk::Loader.new
  loader.push_dir(d)
  loader.inflector.inflect("html_parser" => "HTMLParser")
  loader.setup
  p MyApp::FooBar.new.hi
  p HTMLParser
  loader.eager_load
  p loader.all_expected_cpaths.values.sort
end
# implicit namespace (directory without a file -> autovivified module, autoload on a
# directory), explicit namespace (file + directory, const_added), on_load, reloading
Dir.mktmpdir do |d|
  Dir.mkdir("#{d}/admin")
  File.write("#{d}/admin/user.rb", "module Admin; class User; def self.v = 1; end; end\n")
  Dir.mkdir("#{d}/billing")
  File.write("#{d}/billing.rb", "class Billing; def self.kind = :explicit; end\n")
  File.write("#{d}/billing/invoice.rb", "class Billing::Invoice; def self.total = 42; end\n")
  loads = []
  loader = Zeitwerk::Loader.new
  loader.push_dir(d)
  loader.enable_reloading
  loader.on_load { |cpath, _value, _abspath| loads << cpath }
  loader.setup
  p Admin.class, Admin::User.v
  p Billing.kind, Billing::Invoice.total
  p loads.sort
  File.write("#{d}/admin/user.rb", "module Admin; class User; def self.v = 2; end; end\n")
  loader.reload
  p Admin::User.v
  p Object.const_defined?(:Billing), Billing::Invoice.total
  loader.unload
  p Object.const_defined?(:Admin)
end
