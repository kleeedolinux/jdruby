# -*- encoding: utf-8 -*-
# stub: ipaddr 1.2.8 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed ipaddr 1.2.8,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "ipaddr".freeze
  s.version = "1.2.8".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Akinori MUSHA", "Hajimu UMEMOTO"]
  s.files = ["lib/ipaddr.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.4"])
  s.summary = "A class to manipulate an IP address in ruby".freeze
end
