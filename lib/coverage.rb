# frozen_string_literal: true
# coverage for jdruby (CRuby's is a C extension): the implementation is
# lib/jdruby/coverage.rb (lines / oneshot_lines via the loader hook + :line TracePoint).
require "jdruby/coverage"
