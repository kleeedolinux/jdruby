# -*- encoding: utf-8 -*-
# stub: json 2.18.0 ruby lib
# JDRuby default gem spec for the stdlib json (stdlib-4.0/json, VERSION 2.18.0), like
# CRuby's specifications/default/json-*.gemspec: `require "json"` then goes through
# RubyGems' unresolved-default-spec path, which activates the highest installed json
# (e.g. 3.3.0) instead of loading stdlib's json/ext/*.so straight from $LOAD_PATH. Without
# it a later activation of the json gem loaded a second generator.so (two
# JSON::Ext::Generator::State data types: activejob argument_serialization_test TypeError).

Gem::Specification.new do |s|
  s.name = "json".freeze
  s.version = "2.18.0".freeze

  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Florian Frank".freeze]
  s.date = "2026-01-01"
  s.description = "This is a JSON implementation as a Ruby extension in C.".freeze
  s.files = ["lib/json.rb".freeze, "lib/json/add/core.rb".freeze, "lib/json/common.rb".freeze,
             "lib/json/ext.rb".freeze, "lib/json/ext/generator/state.rb".freeze,
             "lib/json/generic_object.rb".freeze, "lib/json/version.rb".freeze]
  s.homepage = "https://github.com/ruby/json".freeze
  s.licenses = ["Ruby".freeze]
  s.required_ruby_version = Gem::Requirement.new(">= 2.7".freeze)
  s.rubygems_version = "4.0.20".freeze
  s.summary = "JSON Implementation for Ruby".freeze
end
