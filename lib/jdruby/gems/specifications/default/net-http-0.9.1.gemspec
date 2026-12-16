# -*- encoding: utf-8 -*-
# stub: net-http 0.9.1 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed net-http 0.9.1,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "net-http".freeze
  s.version = "0.9.1".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["NARUSE, Yui"]
  s.files = ["lib/net/http.rb", "lib/net/http/exceptions.rb", "lib/net/http/generic_request.rb", "lib/net/http/header.rb", "lib/net/http/proxy_delta.rb", "lib/net/http/request.rb", "lib/net/http/requests.rb", "lib/net/http/response.rb", "lib/net/http/responses.rb", "lib/net/http/status.rb", "lib/net/https.rb"]
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.7.0"])
  s.summary = "HTTP client api for Ruby.".freeze
  s.add_runtime_dependency("uri", [">= 0.11.1"])
end
