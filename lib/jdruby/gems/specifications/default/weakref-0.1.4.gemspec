# -*- encoding: utf-8 -*-
# stub: weakref 0.1.4 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed weakref 0.1.4,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "weakref".freeze
  s.version = "0.1.4".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Yukihiro Matsumoto"]
  s.files = ["lib/weakref.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 0"])
  s.summary = "Allows a referenced object to be garbage-collected.".freeze
  s.add_runtime_dependency("delegate", [">= 0"])
end
