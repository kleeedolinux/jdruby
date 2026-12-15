# frozen_string_literal: true
# Ractor for jdruby (autoloaded from misc.rs): one Ractor, the main one. Enough for libraries
# that ask "am I the main Ractor?" (sidekiq redis_connection.rb, connection_pool) or make
# constants shareable (uri/common.rb). Ractor.new raises: jdruby has no parallel Ractors.
class Ractor
  class Error < StandardError; end
  class RemoteError < Error; end
  class ClosedError < StopIteration; end
  class IsolationError < ArgumentError; end
  class MovedError < Error; end
  class UnsafeError < Error; end

  def self.new(*, **, &)
    raise NotImplementedError, "Ractor.new is not supported by jdruby (single Ractor)"
  end

  MAIN = allocate
  def self.current = MAIN
  def self.main = MAIN
  def self.main? = true
  def self.count = 1
  def name = nil
  def inspect = "#<Ractor:#1 running>"
  alias to_s inspect

  @locals = {}
  def self.[](k) = @locals[k.to_sym]
  def self.[]=(k, v)
    @locals[k.to_sym] = v
  end
  def [](k) = Ractor[k]
  def []=(k, v)
    Ractor[k] = v
  end
  def self.store_if_absent(k)
    @locals.fetch(k.to_sym) { @locals[k.to_sym] = yield(k.to_sym) }
  end

  # Deep-freezes obj (CRuby rb_ractor_make_shareable); copy: true deep-copies first.
  def self.make_shareable(obj, copy: false)
    obj = Marshal.load(Marshal.dump(obj)) if copy && !shareable?(obj)
    seen = {}.compare_by_identity
    stack = [obj]
    until stack.empty?
      o = stack.pop
      next if seen[o] || o.is_a?(Module)
      seen[o] = true
      case o
      when Array then stack.concat(o)
      when Hash
        o.each_pair { |k, v| stack << k << v }
        stack << o.default unless o.default_proc
      when Struct then stack.concat(o.to_a)
      when Range then stack << o.begin << o.end
      end
      o.instance_variables.each { |iv| stack << o.instance_variable_get(iv) }
      o.freeze
    end
    obj
  end

  def self.shareable?(obj)
    seen = {}.compare_by_identity
    stack = [obj]
    until stack.empty?
      o = stack.pop
      next if seen[o] || o.is_a?(Module)
      return false unless o.frozen?
      seen[o] = true
      case o
      when Array then stack.concat(o)
      when Hash then o.each_pair { |k, v| stack << k << v }
      when Struct then stack.concat(o.to_a)
      when Range then stack << o.begin << o.end
      end
      o.instance_variables.each { |iv| stack << o.instance_variable_get(iv) }
    end
    true
  end
end
