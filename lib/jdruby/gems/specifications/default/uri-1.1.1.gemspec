# -*- encoding: utf-8 -*-
# stub: uri 1.1.1 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed uri 1.1.1,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "uri".freeze
  s.version = "1.1.1".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Akira Yamada"]
  s.files = ["lib/uri.rb", "lib/uri/common.rb", "lib/uri/file.rb", "lib/uri/ftp.rb", "lib/uri/generic.rb", "lib/uri/http.rb", "lib/uri/https.rb", "lib/uri/ldap.rb", "lib/uri/ldaps.rb", "lib/uri/mailto.rb", "lib/uri/rfc2396_parser.rb", "lib/uri/rfc3986_parser.rb", "lib/uri/version.rb", "lib/uri/ws.rb", "lib/uri/wss.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.5"])
  s.summary = "URI is a module providing classes to handle Uniform Resource Identifiers".freeze
end
