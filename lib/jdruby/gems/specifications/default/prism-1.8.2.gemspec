# -*- encoding: utf-8 -*-
# stub: prism 1.8.2 ruby lib
# JDRuby default gem spec for the stdlib prism (stdlib-4.0/prism.rb, VERSION 1.8.2), like
# CRuby's specifications/default/prism-1.8.2.gemspec: `require "prism"` then activates the
# highest installed prism gem (e.g. 2.3.0) before loading. Without it stdlib prism.rb loaded,
# its `require "prism/prism"` failed, RubyGems activated prism 2.3.0 for the .so, and the
# two versions mixed (rspec-support Source#ast: Prism::Source.for ArgumentError).

Gem::Specification.new do |s|
  s.name = "prism".freeze
  s.version = "1.8.2".freeze

  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Shopify".freeze]
  s.date = "2026-01-01"
  s.files = ["lib/prism.rb".freeze, "lib/prism/translation/ripper.rb".freeze,
             "lib/prism/translation/parser.rb".freeze, "lib/prism/version.rb".freeze]
  s.homepage = "https://github.com/ruby/prism".freeze
  s.licenses = ["MIT".freeze]
  s.required_ruby_version = Gem::Requirement.new(">= 2.7.0".freeze)
  s.rubygems_version = "4.0.20".freeze
  s.summary = "Prism Ruby parser".freeze
end
