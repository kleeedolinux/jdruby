# -*- encoding: utf-8 -*-
# stub: did_you_mean 2.0.0 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed did_you_mean 2.0.0,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "did_you_mean".freeze
  s.version = "2.0.0".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["Yuki Nishijima"]
  s.files = ["lib/did_you_mean.rb", "lib/did_you_mean/core_ext/name_error.rb", "lib/did_you_mean/experimental.rb", "lib/did_you_mean/formatter.rb", "lib/did_you_mean/formatters/plain_formatter.rb", "lib/did_you_mean/formatters/verbose_formatter.rb", "lib/did_you_mean/jaro_winkler.rb", "lib/did_you_mean/levenshtein.rb", "lib/did_you_mean/spell_checker.rb", "lib/did_you_mean/spell_checkers/key_error_checker.rb", "lib/did_you_mean/spell_checkers/method_name_checker.rb", "lib/did_you_mean/spell_checkers/name_error_checkers.rb", "lib/did_you_mean/spell_checkers/name_error_checkers/class_name_checker.rb", "lib/did_you_mean/spell_checkers/name_error_checkers/variable_name_checker.rb", "lib/did_you_mean/spell_checkers/null_checker.rb", "lib/did_you_mean/spell_checkers/pattern_key_name_checker.rb", "lib/did_you_mean/spell_checkers/require_path_checker.rb", "lib/did_you_mean/tree_spell_checker.rb", "lib/did_you_mean/verbose.rb", "lib/did_you_mean/version.rb"]
  s.licenses = ["MIT"]
  s.required_ruby_version = Gem::Requirement.new([">= 2.5.0"])
  s.summary = "\"Did you mean?\" experience in Ruby".freeze
end
