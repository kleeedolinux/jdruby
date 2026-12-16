# -*- encoding: utf-8 -*-
# stub: syntax_suggest 2.0.3 ruby lib
# JDRuby default gem spec (tools/compat6_default_specs.rb, from CRuby 4.0.9's
# specifications/default): the stdlib copy counts as an installed syntax_suggest 2.0.3,
# so gems depending on it activate (bundled net-ftp needs net-protocol, prime needs
# singleton: ruby/spec library/net-ftp and library/prime).

Gem::Specification.new do |s|
  s.name = "syntax_suggest".freeze
  s.version = "2.0.3".freeze
  s.required_rubygems_version = Gem::Requirement.new(">= 0".freeze) if s.respond_to? :required_rubygems_version=
  s.require_paths = ["lib".freeze]
  s.authors = ["schneems"]
  s.files = ["lib/syntax_suggest.rb", "lib/syntax_suggest/api.rb", "lib/syntax_suggest/around_block_scan.rb", "lib/syntax_suggest/block_expand.rb", "lib/syntax_suggest/capture/before_after_keyword_ends.rb", "lib/syntax_suggest/capture/falling_indent_lines.rb", "lib/syntax_suggest/capture_code_context.rb", "lib/syntax_suggest/clean_document.rb", "lib/syntax_suggest/cli.rb", "lib/syntax_suggest/code_block.rb", "lib/syntax_suggest/code_frontier.rb", "lib/syntax_suggest/code_line.rb", "lib/syntax_suggest/code_search.rb", "lib/syntax_suggest/core_ext.rb", "lib/syntax_suggest/display_code_with_line_numbers.rb", "lib/syntax_suggest/display_invalid_blocks.rb", "lib/syntax_suggest/explain_syntax.rb", "lib/syntax_suggest/left_right_lex_count.rb", "lib/syntax_suggest/lex_all.rb", "lib/syntax_suggest/lex_value.rb", "lib/syntax_suggest/mini_stringio.rb", "lib/syntax_suggest/parse_blocks_from_indent_line.rb", "lib/syntax_suggest/pathname_from_message.rb", "lib/syntax_suggest/priority_engulf_queue.rb", "lib/syntax_suggest/priority_queue.rb", "lib/syntax_suggest/ripper_errors.rb", "lib/syntax_suggest/scan_history.rb", "lib/syntax_suggest/unvisited_lines.rb", "lib/syntax_suggest/version.rb"]
  s.licenses = ["MIT"]
  s.required_ruby_version = Gem::Requirement.new([">= 3.0.0"])
  s.summary = "Find syntax errors in your source in a snap".freeze
end
