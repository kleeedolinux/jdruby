# frozen_string_literal: true

Gem::Specification.new do |s|
  s.name = "jdruby-annotations"
  s.version = "0.1.0"
  s.summary = "No-op JDRuby annotations (final, sealed!, hints) for CRuby"
  s.description = "Lets code annotated for JDRuby (final, sealed!, inline/never_inline/hot/cold/aot, #: signatures) run unchanged on CRuby."
  s.authors = ["JDRuby"]
  s.license = "MIT"
  s.files = ["lib/jdruby/annotations.rb"]
  s.require_paths = ["lib"]
  s.required_ruby_version = ">= 3.0"
end
