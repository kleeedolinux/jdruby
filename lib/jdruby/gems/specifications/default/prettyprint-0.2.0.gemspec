# -*- encoding: utf-8 -*-
# stub: prettyprint 0.2.0 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed prettyprint 0.2.0,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "prettyprint".freeze
  s.version = "0.2.0".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Tanaka Akira"]
  s.files = ["lib/prettyprint.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.3.0"])
  s.summary = "Implements a pretty printing algorithm for readable structure.".freeze
end
