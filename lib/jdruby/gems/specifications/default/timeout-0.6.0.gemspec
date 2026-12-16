# -*- encoding: utf-8 -*-
# stub: timeout 0.6.0 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed timeout 0.6.0,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "timeout".freeze
  s.version = "0.6.0".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Yukihiro Matsumoto"]
  s.files = ["lib/timeout.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.6.0"])
  s.summary = "Auto-terminate potentially long-running operations in Ruby.".freeze
end
