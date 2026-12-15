# -*- encoding: utf-8 -*-
# stub: ffi 1.17.99 ruby lib
# JDRuby default gem stub: `require "ffi"` is jdruby's built-in FFI layer
# (crates/jdruby-native/src/ffi.rb), so RubyGems/Bundler must treat the ffi dependency
# (listen -> rb-inotify, ethon, selenium-webdriver, ...) as satisfied instead of building
# the C extension. Version 1.17.99 sorts above every released 1.17.x so the resolver picks
# this default spec over the rubygems.org one (Bundler only prefers installed default gems
# when no remote spec has the same version); FFI::VERSION matches it.

Gem::Specification.new do |s|
  s.name = "ffi".freeze
  s.version = "1.17.99".freeze

  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Wayne Meissner".freeze]
  s.date = "2026-01-01"
  s.description = "Ruby FFI library (jdruby built-in implementation)".freeze
  s.files = ["lib/ffi.rb".freeze]
  s.homepage = "https://github.com/ffi/ffi/wiki".freeze
  s.licenses = ["BSD-3-Clause".freeze]
  s.required_ruby_version = Gem::Requirement.new(">= 2.5".freeze)
  s.rubygems_version = "4.0.20".freeze
  s.summary = "Ruby FFI".freeze
end
