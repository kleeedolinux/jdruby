# REFERENCE-ONLY shim (tools/gemtest.sh puts this dir on the reference's -I path).
# The reference build on the box has no libyaml, hence no psych: `require "yaml"` fails
# and every gem that merely loads yaml (i18n, activesupport, rails) cannot even be
# required. This stub makes `require "yaml"` succeed; any actual YAML use raises, so a
# smoke script that touches YAML shows up as a reference failure, never as a silent match.
module Psych
  VERSION = "5.3.1"
  LIBYAML_VERSION = "0.0.0-refshim"
  class Exception < ::RuntimeError; end
  class SyntaxError < Exception; end
  class BadAlias < Exception; end
  class DisallowedClass < Exception; end
  class Error < Exception; end
  class << self; attr_accessor :load_tags, :dump_tags, :domain_types; end
  self.load_tags = {}; self.dump_tags = {}; self.domain_types = {}
  %i[load safe_load unsafe_load load_file safe_load_file unsafe_load_file dump safe_dump parse parse_stream
     dump_stream to_json load_stream].each do |m|
    define_singleton_method(m) { |*| raise NotImplementedError, "reference has no psych (refshim)" }
  end
end
