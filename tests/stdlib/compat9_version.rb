require "rbconfig"
p RUBY_VERSION, RUBY_RELEASE_DATE, RUBY_PATCHLEVEL, RUBY_ENGINE, RUBY_ENGINE_VERSION
p RUBY_ENGINE_VERSION == RUBY_VERSION
p RbConfig::CONFIG.values_at("ruby_version", "MAJOR", "MINOR", "TEENY", "PATCHLEVEL", "RUBY_PROGRAM_VERSION", "RUBY_API_VERSION")
p defined?(Gem)
p Gem::Version.new(RUBY_VERSION) >= Gem::Version.new("4.0.9")
p defined?(Gem::Specification) ? :spec : :nospec
