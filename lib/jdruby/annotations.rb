# frozen_string_literal: true

# JDRuby annotations, v0 (docs/annotations.md). Valid Ruby: the same file
# runs on CRuby with the shim gem (shim/jdruby-annotations), where every
# annotation is a no-op.
#
#   require "jdruby/annotations"
#   class Vec
#     extend JDRuby::Annotations
#     #: (Integer, Integer) -> Integer       typed signature (entry check)
#     final def dot(a, b) = a * b          # cannot be redefined/overridden
#     never_inline def slow_path(x) = x    # hints: inline never_inline hot cold aot
#     sealed!                              # last statement: the class is closed
#   end
#
# Checked promises raise at the point of violation:
# * redefining a `final` method in its class, or overriding it in a
#   subclass -> FrozenError (the final method stays in place);
# * after `sealed!`: defining, aliasing, removing or undefining a method of
#   the class, including/prepending a module into it, or subclassing it in
#   another file -> JDRuby::SealedError (a TypeError);
# * a call whose argument violates a `#:` signature -> TypeError at method
#   entry (emitted by the compiler; nothing here).
module JDRuby
  class SealedError < TypeError; end

  module Annotations
    # ---- hints: erased, never change behaviour (read by the compiler) ----
    def inline(name = nil) = name
    def never_inline(name = nil) = name
    def hot(name = nil) = name
    def cold(name = nil) = name
    def aot(name = nil) = name

    # ---- checked promises ----
    def final(*names)
      tbl = (@__jdruby_final ||= {})
      names.each { |n| tbl[n.to_sym] = instance_method(n) }
      names.size == 1 ? names[0] : names
    end

    def sealed!
      @__jdruby_sealed_defs = (instance_methods(false) + private_instance_methods(false)).to_h { |n| [n, instance_method(n)] }
      @__jdruby_sealed = caller_locations(1, 1)&.first&.path || true
      nil
    end

    def method_added(name)
      super
      return if @__jdruby_restoring
      if instance_variable_defined?(:@__jdruby_sealed) && @__jdruby_sealed
        __jdruby_undo_add(name)
        raise SealedError, "can't add method #{name} to sealed #{self}"
      end
      ancestors.drop(1).each do |a|
        f = a.instance_variable_get(:@__jdruby_final) if a.instance_variable_defined?(:@__jdruby_final)
        next unless f&.key?(name)
        remove_method(name)
        raise FrozenError, "can't override final method #{a}##{name} in #{self}"
      end
      f = @__jdruby_final if instance_variable_defined?(:@__jdruby_final)
      if f&.key?(name)
        old = f[name]
        unless old == instance_method(name)
          @__jdruby_restoring = true
          begin
            define_method(name, old)
          ensure
            @__jdruby_restoring = false
          end
          raise FrozenError, "can't redefine final method #{self}##{name}"
        end
      end
    end

    def remove_method(*names)
      if !@__jdruby_restoring && instance_variable_defined?(:@__jdruby_sealed) && @__jdruby_sealed
        raise SealedError, "can't remove method #{names.first} from sealed #{self}"
      end
      super
    end

    def undef_method(*names)
      if instance_variable_defined?(:@__jdruby_sealed) && @__jdruby_sealed
        raise SealedError, "can't undefine method #{names.first} of sealed #{self}"
      end
      super
    end

    def method_undefined(name)
      super
      return unless instance_variable_defined?(:@__jdruby_sealed) && @__jdruby_sealed
      raise SealedError, "can't undefine method #{name} of sealed #{self}"
    end

    def include(*mods)
      if instance_variable_defined?(:@__jdruby_sealed) && @__jdruby_sealed
        raise SealedError, "can't include into sealed #{self}"
      end
      super
    end

    def prepend(*mods)
      if instance_variable_defined?(:@__jdruby_sealed) && @__jdruby_sealed
        raise SealedError, "can't prepend into sealed #{self}"
      end
      super
    end

    def inherited(sub)
      super
      s = @__jdruby_sealed if instance_variable_defined?(:@__jdruby_sealed)
      return unless s
      file = caller_locations(1, 1)&.first&.path
      if s != true && file != s
        raise SealedError, "can't subclass sealed #{self} outside #{s}"
      end
    end

    private

    def __jdruby_undo_add(name)
      @__jdruby_restoring = true
      begin
        remove_method(name)
        old = @__jdruby_sealed_defs[name]
        define_method(name, old) if old
      rescue NameError
        nil
      ensure
        @__jdruby_restoring = false
      end
    end
  end
end
