# frozen_string_literal: true
# Ractors use green Ruby threads. The runtime owns their private state,
# mailboxes, graph transfer and completion. The Ruby layer handles the
# public constructor, joins, selection and remote exception reporting.
class Ractor
  class Error < RuntimeError; end
  class RemoteError < Error
    attr_reader :ractor
  end
  class ClosedError < StopIteration; end
  class IsolationError < Error; end
  class MovedError < Error; end
  class UnsafeError < Error; end
  # what the sender's object becomes after send(obj, move: true) (CRuby ractor.c)
  MovedObject = Thread.__send__(:__jd_moved_class)
  class MovedObject
    def method_missing(*) = ::Kernel.raise(::Ractor::MovedError, "can not send any methods to a moved object")
    %i[__send__ ! == != __id__ equal? instance_eval instance_exec].each do |m|
      alias_method m, :method_missing
      public m
    end
  end

  class Port
    def send(obj, move: false)
      __send_message(obj, move)
    end
    alias << send
  end
  MAIN = Thread.__send__(:__jd_ractor_setup, self, Port)

  def self.new(*args, name: nil, &block)
    raise ArgumentError, "must be called with a block" unless block
    unless name.nil?
      name = String.try_convert(name) || raise(TypeError, "no implicit conversion of #{name.class} into String")
      raise ArgumentError, "string contains null byte" if name.include?("\0")
      raise ArgumentError, "ASCII incompatible encoding (#{name.encoding.name})" unless name.encoding.ascii_compatible?
      name = name.dup.freeze unless name.frozen?
    end
    unless @warned
      @warned = true
      Kernel.warn("Ractor API is experimental and may change in future versions of Ruby.", uplevel: 1, category: :experimental)
    end
    loc = caller_locations(1, 1).first
    location = loc && "#{loc.path}:#{loc.lineno}".freeze
    __start(name, location, args, block)
  end

  def dup = raise(TypeError, "allocator undefined for Ractor")
  def clone(freeze: nil) = raise(TypeError, "allocator undefined for Ractor")
  # :nodoc: runtime vm.rs, plain global read/written once a Ractor exists (CRuby rb_gvar_get)
  def self.__jd_gv_check(name)
    return if Thread.__send__(:__jd_current_ractor).nil?
    bt = caller(1).reject { |l| l.start_with?(__FILE__) }
    raise Ractor::IsolationError, "can not access global variable #{name} from non-main Ractor", bt
  end
  # :nodoc: compat11, runtime vm.rs ractor_iso_check: kind 0 class variable read, 1 constant
  # read, 2 constant write from a non-main Ractor with an unshareable value
  def self.__jd_iso_check(kind, base, name, val)
    return if Thread.__send__(:__jd_current_ractor).nil?
    # compat12: kind 4 = instance_variable_get/set on a shareable unfrozen object (val = it)
    if kind == 4
      return unless shareable?(val)
      raise Ractor::IsolationError, "can not access instance variables of shareable objects from non-main Ractors", caller(1).reject { |l| l.start_with?(__FILE__) }
    end
    return if shareable?(val)
    if kind == 3 || kind == 1
      # JDRuby's own library code (this file, Monitor, socket_so.rb ...) keeps state in
      # class ivars and constants that CRuby keeps in C
      loc = caller_locations(1, 3).reject { |l| l.label.to_s.include?("instance_variable_") }.first
      return if loc.nil? || loc.path.start_with?(__dir__)
    end
    # The IO globals are Ractor-local. The STDIN/STDOUT/STDERR constants
    # still name ordinary, non-shareable objects owned by the main Ractor.
    return if kind == 1 && %i[ENV ARGF].include?(name)
    # require/load from a Ractor runs as on the main Ractor in CRuby 4.0
    return if caller_locations.any? { |l| (lb = l.label.to_s).include?("<top (required)>") || lb.end_with?("#require", "#require_relative", "#load") }
    bt = caller(1).reject { |l| l.start_with?(__FILE__) }
    case kind
    when 0
      raise Ractor::IsolationError, "can not access class variables from non-main Ractors (#{name} from #{base})", bt
    when 1
      owner = ([base] + base.ancestors + [Object]).find { |m| m.const_defined?(name, false) } || base
      raise Ractor::IsolationError, "can not access non-shareable objects in constant #{owner}::#{name} by non-main Ractor.", bt
    when 3
      raise Ractor::IsolationError, "can not get unshareable values from instance variables of classes/modules from non-main Ractors (#{name} from #{base})", bt
    else
      raise Ractor::IsolationError, "can not set constants with non-shareable objects by non-main Ractors", bt
    end
  end
  def inspect
    id, name, loc, done = __description
    "#<Ractor:##{id}#{name ? " #{name}" : ""}#{loc ? " #{loc}" : ""} #{done ? "terminated" : "running"}>"
  end
  alias to_s inspect

  # Copy or move the whole graph in the runtime. The sender's objects
  # change state only after all fields have been transferred successfully.
  def self.__copy(obj, move = false) # :nodoc:
    Thread.__send__(:__jd_ractor_copy, obj, move)
  end

  def send(obj, move: false)
    default_port.send(obj, move: move)
    self
  end
  alias << send
  def self.receive = current.default_port.receive
  def self._require(feature)
    return super if main?
    Kernel.require(feature)
  end
  class << self
    alias recv receive
  end
  private def receive = default_port.receive
  alias recv receive
  def close = default_port.close

  def join
    port = Port.new
    monitor(port)
    __take if port.receive == :aborted
    self
  ensure
    port&.close
  end
  def value
    raise Ractor::Error, "Ractor#value cannot be called on the main Ractor" if equal?(MAIN)
    join
    __take
  end
  private def __take
    failure, result = __result
    if failure
      err = RemoteError.new("thrown by remote Ractor.")
      err.instance_variable_set(:@ractor, self)
      raise err, cause: result
    end
    result
  end

  # Ractor.select(*ports_or_ractors): the first ready one, [port, obj] or [ractor, value]
  def self.select(*ports)
    raise ArgumentError, "specify at least one Ractor::Port or Ractor" if ports.empty?
    monitors = {}.compare_by_identity
    seen = {}.compare_by_identity
    begin
      handles = ports.map do |arg|
        case arg
        when Ractor
          port = Port.new
          monitors[port] = arg
          arg.monitor(port)
        when Port
          raise ArgumentError, "already added" if seen[arg]
          seen[arg] = true
          port = arg
        else
          raise ArgumentError, "should be Ractor::Port or Ractor"
        end
        port
      end
      idx, msg = __select_ports(handles)
      target = ports[idx]
      [target, Ractor === target ? target.value : msg]
    ensure
      monitors.each_pair do |port, owner|
        owner.unmonitor(port)
        port.close
      end
    end
  end

  def self.shareable_proc(self: nil, &b)
    raise ArgumentError, "tried to create Proc object without a block" unless b
    # compat12: a copy whose self is the self: argument (the original keeps its self)
    s = binding.local_variable_get(:self)
    raise Ractor::IsolationError, "self should be shareable: #{s.inspect}" unless shareable?(s)
    Thread.__send__(:__jd_ractor_proc, b, s, :proc)
  end
  def self.shareable_lambda(self: nil, &b)
    raise ArgumentError, "tried to create Proc object without a block" unless b
    s = binding.local_variable_get(:self)
    raise Ractor::IsolationError, "self should be shareable: #{s.inspect}" unless shareable?(s)
    Thread.__send__(:__jd_ractor_proc, b, s, :lambda)
  end

  def self.[](k) = current[k]
  def self.[]=(k, v)
    current[k] = v
  end
  # Deep-freezes obj (CRuby rb_ractor_make_shareable); copy: true deep-copies first.
  def self.make_shareable(obj, copy: false)
    Thread.__send__(:__jd_make_shareable, copy ? __copy(obj) : obj)
  end

  # :nodoc: compat11: trap from a non-main Ractor needs an isolated handler (CRuby)
  module TrapIsolation
    def self.check(b)
      if b && !Ractor.main? && !(outer = b.__jd_outer_vars).empty?
        raise ArgumentError, "can not isolate a Proc because it accesses outer variables (#{outer.join(", ")})."
      end
    end
    def trap(*a, &b)
      Ractor::TrapIsolation.check(b)
      super
    end
    private :trap
  end
  Kernel.prepend(TrapIsolation)
  Signal.singleton_class.prepend(Module.new do
    def trap(*a, &b)
      Ractor::TrapIsolation.check(b)
      super
    end
  end)

  def self.shareable?(obj)
    Thread.__send__(:__jd_ractor_shareable, obj)
  end
end
