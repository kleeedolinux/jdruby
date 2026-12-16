# -*- encoding: utf-8 -*-
# stub: optparse 0.8.1 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed optparse 0.8.1,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "optparse".freeze
  s.version = "0.8.1".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Nobu Nakada"]
  s.files = ["lib/optionparser.rb", "lib/optparse.rb", "lib/optparse/ac.rb", "lib/optparse/date.rb", "lib/optparse/kwargs.rb", "lib/optparse/shellwords.rb", "lib/optparse/time.rb", "lib/optparse/uri.rb", "lib/optparse/version.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.5.0"])
  s.summary = "OptionParser is a class for command-line option analysis.".freeze
end
