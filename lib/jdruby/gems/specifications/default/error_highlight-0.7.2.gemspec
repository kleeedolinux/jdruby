# -*- encoding: utf-8 -*-
# stub: error_highlight 0.7.2 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed error_highlight 0.7.2,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "error_highlight".freeze
  s.version = "0.7.2".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Yusuke Endoh"]
  s.files = ["lib/error_highlight.rb", "lib/error_highlight/base.rb", "lib/error_highlight/core_ext.rb", "lib/error_highlight/formatter.rb", "lib/error_highlight/version.rb"]
  s.licenses = ["MIT"]
  s.required_ruby_version = Gem::Requirement.new([">= 3.2.0"])
  s.summary = "Shows a one-line code snippet with an underline in the error backtrace".freeze
end
