# -*- encoding: utf-8 -*-
# stub: stringio 3.2.0 ruby lib
# JDRuby default gem spec: StringIO is built into jdruby (crates/jdruby-core stringio.rs),
# CRuby ships it as the default gem stringio 3.2.0 (a C extension). Listed so gems that
# depend on stringio activate (open-uri). No files: `require "stringio"` keeps resolving
# to the built-in.

Gem::Specification.new do |s|
  s.name = "stringio".freeze
  s.version = "3.2.0".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Nobu Nakada", "Charles Oliver Nutter"]
  s.files = []
  s.licenses = ["Ruby", "BSD-2-Clause"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.7"])
  s.summary = "Pseudo IO on String".freeze
end
