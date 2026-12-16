# frozen_string_literal: true

# CRuby shim of JDRuby's annotations (docs/annotations.md in the JDRuby
# repository): every annotation is a no-op, so annotated code runs unchanged
# on any Ruby. `#:` signatures are comments and need nothing.
module JDRuby
  class SealedError < TypeError; end

  module Annotations
    def inline(name = nil) = name
    def never_inline(name = nil) = name
    def hot(name = nil) = name
    def cold(name = nil) = name
    def aot(name = nil) = name
    def final(*names) = names.size == 1 ? names[0] : names
    def sealed! = nil
  end
end
