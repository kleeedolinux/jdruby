# frozen_string_literal: true
# jdruby replacement for timeout.rb (same API as timeout 0.6.0).
#
# CRuby's version interrupts the block from a watcher thread. jdruby has no
# preemptive threads yet, so the deadline is registered with the runtime
# (JDRuby.with_deadline) and enforced by blocking operations (sleep, ...):
# a block that only computes is not interrupted.
module Timeout
  VERSION = "0.6.0"

  class ExitException < Exception
    def exception(*) # :nodoc:
      self
    end
  end

  class Error < RuntimeError
    def self.handle_timeout(message) # :nodoc:
      exc = ExitException.new(message)
      begin
        yield exc
      rescue ExitException => e
        raise new(message) if exc.equal?(e)
        raise
      end
    end

    def exception(*) # :nodoc:
      self
    end
  end

  def self.timeout(sec, klass = nil, message = nil, &block)   #:yield: +sec+
    return yield(sec) if sec == nil or sec.zero?
    raise ArgumentError, "Timeout sec must be a non-negative number" if 0 > sec

    message ||= "execution expired"
    perform = Proc.new do |exc|
      exc = exc.new(message) if exc.is_a?(Class)
      return JDRuby.with_deadline(sec.to_f, exc) { yield(sec) }
    end
    if klass
      perform.call(klass)
    else
      Error.handle_timeout(message, &perform)
    end
  end

  private def timeout(*args, &block)
    Timeout.timeout(*args, &block)
  end
end
