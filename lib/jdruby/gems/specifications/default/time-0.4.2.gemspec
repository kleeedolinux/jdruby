# -*- encoding: utf-8 -*-
# stub: time 0.4.2 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed time 0.4.2,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "time".freeze
  s.version = "0.4.2".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Tanaka Akira"]
  s.files = ["lib/time.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.4.0"])
  s.summary = "Extends the Time class with methods for parsing and conversion.".freeze
  s.add_runtime_dependency("date", [">= 0"])
end
