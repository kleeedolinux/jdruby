# frozen_string_literal: true
require 'objspace.so'

# Like CRuby's tracing helper, annotate bare p calls without changing inspect.
module Kernel
  def p(*values)
    values.each do |value|
      path = ObjectSpace.allocation_sourcefile(value)
      if path
        puts "#{value.inspect} @ #{path}:#{ObjectSpace.allocation_sourceline(value)}"
      else
        puts value.inspect
      end
    end
  end
end

ObjectSpace.trace_object_allocations_start
warn "objspace/trace is enabled"
